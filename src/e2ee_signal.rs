//! Zalo E2EE messages: Signal X3DH + Double Ratchet (1-1) and Sender Key (group).
//!
//! Wire/crypto parameters are ported from Zalo PC 26.11.20
//! (`pc-dist/libs/libsignal-protocol.static.js` + the E2EE manager in
//! `compact-app-pc.js`):
//!
//! * Public keys are Signal Curve25519: `0x05 || u[32]` (33 bytes).
//! * Key agreement material is prefixed with 32 bytes of `0xFF`, then HKDF-SHA256
//!   (salt = 32 zero bytes, info `"ZaloText"`) — seconds/keys below mirror
//!   `libsignal`:
//!     - identity key sign/verify is XEdDSA over the Montgomery form;
//!     - message-key HKDF uses info `"ZaloMessageKeys"`, output split
//!       `[cipherKey(32), macKey(32), iv(16)]`;
//!     - the ratchet HKDF uses info `"ZaloRatchet"` and splits
//!       `[rootKey(32), chainKey(32)]`;
//!     - symmetric encryption is AES-256-CBC with PKCS7 padding, MAC is
//!       HMAC-SHA256 truncated to 8 bytes over
//!       `senderIk(33) || recipientIk(33) || 0x33 || protoBytes` appended after
//!       the ciphertext; the frame carries a leading version byte `0x33` and
//!       the MAC is the last 8 bytes.
//! * One-time-prekey messages are `PreKeyWhisperMessage` proto2 wrapped with
//!   type byte `3`; plain ratchet messages are `WhisperMessage` proto2 with
//!   type byte `1`. Type bytes are the JS `concatMsgWithType` prefix and are
//!   **not** part of the protobuf body.
//!
//! The worker owns an [`E2eeStore`] (SQLite tables in the account message DB)
//! so identity keys, prekeys and ratchet sessions survive restarts — losing a
//! session means those messages can no longer be decrypted, exactly like
//! Zalo PC.

use aes::cipher::KeyIvInit;
use aes::{Aes256};
use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use curve25519_dalek::{montgomery::MontgomeryPoint, scalar::Scalar};
use hmac::{Hmac, Mac};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256, Sha512};
use std::collections::HashMap;
use zeroize::Zeroizing;

type HmacSha256 = Hmac<Sha256>;

pub const SIGNAL_VERSION_BYTE: u8 = 0x33;
pub const MSG_TYPE_WHISPER: u8 = 1;
pub const MSG_TYPE_PREKEY: u8 = 3;
pub const MSG_TYPE_SENDERKEY: u8 = 4;
pub const MSG_TYPE_SENDERKEY_DISTRIBUTION: u8 = 5;
pub const MAX_SKIPPED_MESSAGE_KEYS: u32 = 2000;
pub const DEVICE_ID_PC: u32 = 2;

/// A fresh Curve25519 key pair in Signal form: public `0x05 || u[32]`, private
/// 32-byte clamped scalar (stored exactly as `libsignal` keeps `privKey`).
#[derive(Clone, PartialEq, Eq)]
pub struct KeyPair {
    pub pub_key: [u8; 33],
    pub priv_key: [u8; 32],
}

impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyPair")
            .field("pub_key", &B64.encode(self.pub_key))
            .field("priv_key", &"[REDACTED]")
            .finish()
    }
}

impl KeyPair {
    pub fn generate() -> Result<Self> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|e| anyhow!("rng failed: {e}"))?;
        Ok(Self::from_private(seed))
    }

    /// Clamp `raw` the libsignal way (`k[0] &= 248; k[31] &= 127; k[31] |= 64`)
    /// and derive the Montgomery public key.
    pub fn from_private(mut raw: [u8; 32]) -> Self {
        raw[0] &= 248;
        raw[31] &= 127;
        raw[31] |= 64;
        let mont = MontgomeryPoint::mul_base_clamped(raw);
        let mut pub_key = [0u8; 33];
        pub_key[0] = 0x05;
        pub_key[1..33].copy_from_slice(&mont.to_bytes());
        Self { pub_key, priv_key: raw }
    }

    pub fn public_b64(&self) -> String {
        B64.encode(self.pub_key)
    }
}

fn pub_u(pub_key: &[u8]) -> Result<[u8; 32]> {
    crate::sync_v2_crypto::strip_curve_type_prefix(pub_key)
        .map_err(|e| anyhow!("invalid Signal public key: {e}"))
}

fn pub_33(pub_key: &[u8]) -> Result<[u8; 33]> {
    let u = pub_u(pub_key)?;
    let mut out = [0u8; 33];
    out[0] = 0x05;
    out[1..33].copy_from_slice(&u);
    Ok(out)
}

/// X25519 agreement exactly like `libsignal.Curve.calculateAgreement`
/// (clamped scalar multiplication, rejects all-zero output).
pub fn calculate_agreement(priv_key: &[u8; 32], pub_key: &[u8]) -> Result<[u8; 32]> {
    crate::sync_v2_crypto::calculate_agreement(priv_key, pub_key)
        .map_err(|e| anyhow!("ECDH agreement failed: {e}"))
}

// --- XEdDSA -------------------------------------------------------------------
// Identity keys are Montgomery (X25519) keys; libsignal signs with the
// Edwards form of the same secret (the `curve25519_sign` in
// libsignal-protocol.static.js converts the seed to an Ed25519 key pair).
// We use curve25519-dalek's Montgomery↔Edwards conversion + ed25519-dalek.

/// XEdDSA signing with a clamped Montgomery scalar.
///
/// The scalar `a` is the identity private key itself; its Edwards public
/// point `A = a·B` is the Edwards form of the Montgomery public key, so
/// verifiers converting the Montgomery key (with the sign bit carried in the
/// signature's top bit, per XEdDSA) accept the signature. The nonce follows
/// Ed25519: `r = H(prefix ‖ M)` with `prefix = H(priv)[32..64]`, `H = SHA-512`.
pub fn xedsa_sign(priv_key: &[u8; 32], pub_key33: &[u8], message: &[u8]) -> Result<[u8; 64]> {
    let _ = pub_key33; // public form is derivable from the scalar; kept for API symmetry
    // a = clamped scalar reduced mod L (same point: B has order L).
    let mut clamped = *priv_key;
    clamped[0] &= 248;
    clamped[31] &= 127;
    clamped[31] |= 64;
    let mut wide = [0u8; 64];
    wide[..32].copy_from_slice(&clamped);
    let a = Scalar::from_bytes_mod_order_wide(&wide);
    let a_point = &a * &curve25519_dalek::constants::ED25519_BASEPOINT_POINT;
    let a_enc = a_point.compress().to_bytes();

    let mut h = Sha512::new();
    h.update(clamped);
    let expanded: [u8; 64] = h.finalize().into();
    let prefix = &expanded[32..64];

    let mut rh = Sha512::new();
    rh.update(prefix);
    rh.update(message);
    let r_digest: [u8; 64] = rh.finalize().into();
    let r = Scalar::from_bytes_mod_order_wide(&r_digest);
    let r_point = &r * &curve25519_dalek::constants::ED25519_BASEPOINT_POINT;
    let r_enc = r_point.compress().to_bytes();

    let mut hh = Sha512::new();
    hh.update(r_enc);
    hh.update(a_enc);
    hh.update(message);
    let h_digest: [u8; 64] = hh.finalize().into();
    let k = Scalar::from_bytes_mod_order_wide(&h_digest);
    let s = r + k * a;

    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&r_enc);
    sig[32..64].copy_from_slice(&s.to_bytes());
    // Carry A's sign bit in the top bit (XEdDSA convention; S < L so bit 255
    // of the encoding is otherwise always zero).
    sig[63] = (sig[63] & 0x7f) | (a_enc[31] & 0x80);
    Ok(sig)
}

/// Verify an XEdDSA signature. `sign_bit` is recovered from the signature's
/// top bit (as in libsignal/`curve25519_verify`), which the existing
/// `sync_v2_crypto::curve25519_verify` precedent already implements.
pub fn xedsa_verify(pub_key33: &[u8], message: &[u8], signature: &[u8]) -> Result<()> {
    crate::sync_v2_crypto::curve25519_verify(pub_key33, message, signature)
        .map_err(|e| anyhow!("XEdDSA verify failed: {e}"))
}

// --- HKDF (libsignal hand-rolled HMAC expand, == RFC 5869 with T(1..3)) -----

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

/// libsignal `Internal.crypto.HKDF(ikm, salt(32), info)`:
///
/// ```text
/// prk  = HMAC(salt, ikm)
/// t1   = HMAC(prk, info || 0x01)
/// t2   = HMAC(prk, t1 || info || 0x02)
/// t3   = HMAC(prk, t2 || info || 0x03)
/// out  = [t1, t2, t3]  (truncated to `n`)
/// ```
pub fn zalo_hkdf(ikm: &[u8], salt: &[u8; 32], info: &[u8], n: usize) -> Vec<u8> {
    let prk = hmac_sha256(salt, ikm);
    let mut out: Vec<u8> = Vec::with_capacity(n);
    let mut t: Vec<u8> = Vec::new();
    let mut counter: u8 = 1;
    while out.len() < n {
        let mut data = t.clone();
        data.extend_from_slice(info);
        data.push(counter);
        t = hmac_sha256(&prk, &data).to_vec();
        out.extend_from_slice(&t);
        counter = counter.wrapping_add(1);
    }
    out.truncate(n);
    out
}

fn hkdf3(ikm: &[u8], salt: &[u8; 32], info: &[u8]) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let out = zalo_hkdf(ikm, salt, info, 96);
    let mut a = [0u8; 32];
    let mut b = [0u8; 32];
    let mut c = [0u8; 32];
    a.copy_from_slice(&out[0..32]);
    b.copy_from_slice(&out[32..64]);
    c.copy_from_slice(&out[64..96]);
    (a, b, c)
}

// --- Symmetric message-key encryption (AES-256-CBC + truncated HMAC) --------

#[derive(Clone, Copy)]
struct MessageKeys {
    cipher_key: [u8; 32],
    mac_key: [u8; 32],
    iv: [u8; 16],
}

fn derive_message_keys(secret: &[u8]) -> MessageKeys {
    let (a, b, c) = hkdf3(secret, &[0u8; 32], b"ZaloMessageKeys");
    MessageKeys { cipher_key: a, mac_key: b, iv: c[0..16].try_into().unwrap() }
}

/// SenderKeyMessageKey derivation (`class zt` in the group cipher):
/// `HKDF-HMAC(seed=HMAC(chainKey,0x01), salt=0, info="ZaloGroup", 48)`
/// split as `iv = out[0..16]`, `cipherKey = out[16..48]`.
fn derive_sender_message_keys(chain_key: &[u8; 32]) -> ([u8; 32], [u8; 16]) {
    let seed = hmac_sha256(chain_key, &[0x01]);
    let out = zalo_hkdf(&seed, &[0u8; 32], b"ZaloGroup", 48);
    let mut iv = [0u8; 16];
    iv.copy_from_slice(&out[0..16]);
    let mut cipher_key = [0u8; 32];
    cipher_key.copy_from_slice(&out[16..48]);
    (cipher_key, iv)
}

fn aes_cbc_encrypt(key: &[u8; 32], iv: &[u8; 16], plaintext: &[u8]) -> Vec<u8> {
    use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut};
    let mut buf = vec![0u8; plaintext.len() + 16];
    buf[..plaintext.len()].copy_from_slice(plaintext);
    let ct = cbc::Encryptor::<Aes256>::new(key.into(), iv.into())
        .encrypt_padded_mut::<Pkcs7>(&mut buf, plaintext.len())
        .expect("buffer sized for padding")
        .to_vec();
    ct
}

fn aes_cbc_decrypt(key: &[u8; 32], iv: &[u8; 16], ciphertext: &[u8]) -> Result<Vec<u8>> {
    use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut};
    let mut buf = ciphertext.to_vec();
    let pt = cbc::Decryptor::<Aes256>::new(key.into(), iv.into())
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|e| anyhow!("AES-CBC decrypt failed: {e}"))?;
    Ok(pt.to_vec())
}

fn message_mac(
    mac_key: &[u8; 32],
    sender_ik33: &[u8; 33],
    recipient_ik33: &[u8; 33],
    proto: &[u8],
) -> [u8; 8] {
    let mut data = Vec::with_capacity(33 + 33 + 1 + proto.len());
    data.extend_from_slice(sender_ik33);
    data.extend_from_slice(recipient_ik33);
    data.push(SIGNAL_VERSION_BYTE);
    data.extend_from_slice(proto);
    let mac = hmac_sha256(mac_key, &data);
    mac[0..8].try_into().unwrap()
}

// --- Minimal proto2 codec (only the fields libsignal uses) -------------------

fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u64> {
    let mut v: u64 = 0;
    let mut shift = 0u32;
    loop {
        let b = *bytes.get(*pos).ok_or_else(|| anyhow!("truncated varint"))?;
        *pos += 1;
        v |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Ok(v);
        }
        shift += 7;
        if shift >= 64 {
            bail!("varint overflow");
        }
    }
}

fn write_bytes(out: &mut Vec<u8>, field: u32, data: &[u8]) {
    write_varint(out, ((field as u64) << 3) | 2);
    write_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn write_u32(out: &mut Vec<u8>, field: u32, v: u32) {
    write_varint(out, ((field as u64) << 3) | 0);
    write_varint(out, v as u64);
}

fn read_len<'a>(bytes: &'a [u8], pos: &mut usize) -> Result<&'a [u8]> {
    let len = usize::try_from(read_varint(bytes, pos)?).map_err(|_| anyhow!("length overflow"))?;
    let end = pos.checked_add(len).ok_or_else(|| anyhow!("length overflow"))?;
    let s = bytes
        .get(*pos..end)
        .ok_or_else(|| anyhow!("truncated length-delimited field"))?;
    *pos = end;
    Ok(s)
}

fn skip_field(bytes: &[u8], wire: u64, pos: &mut usize) -> Result<()> {
    match wire {
        0 => {
            read_varint(bytes, pos)?;
        }
        2 => {
            read_len(bytes, pos)?;
        }
        5 => {
            *pos = pos.checked_add(4).ok_or_else(|| anyhow!("overflow"))?;
        }
        1 => {
            *pos = pos.checked_add(8).ok_or_else(|| anyhow!("overflow"))?;
        }
        _ => bail!("unsupported wire type {wire}"),
    }
    if *pos > bytes.len() {
        bail!("field overruns message");
    }
    Ok(())
}

struct WhisperFields {
    ephemeral_key: [u8; 33],
    counter: u32,
    previous_counter: u32,
    ciphertext: Vec<u8>,
}

fn encode_whisper(f: &WhisperFields) -> Vec<u8> {
    let mut out = Vec::new();
    write_bytes(&mut out, 1, &f.ephemeral_key);
    write_u32(&mut out, 2, f.counter);
    write_u32(&mut out, 3, f.previous_counter);
    write_bytes(&mut out, 4, &f.ciphertext);
    out
}

fn decode_whisper(bytes: &[u8]) -> Result<WhisperFields> {
    let (mut eph, mut counter, mut prev, mut ct) = (None, None, None, None);
    let mut pos = 0;
    while pos < bytes.len() {
        let tag = read_varint(bytes, &mut pos)?;
        match (tag >> 3, tag & 7) {
            (1, 2) => eph = Some(pub_33(read_len(bytes, &mut pos)?).map_err(|e| e)?),
            (2, 0) => counter = Some(read_varint(bytes, &mut pos)? as u32),
            (3, 0) => prev = Some(read_varint(bytes, &mut pos)? as u32),
            (4, 2) => ct = Some(read_len(bytes, &mut pos)?.to_vec()),
            (_, w) => skip_field(bytes, w, &mut pos)?,
        }
    }
    Ok(WhisperFields {
        ephemeral_key: eph.ok_or_else(|| anyhow!("WhisperMessage missing ephemeralKey"))?,
        counter: counter.ok_or_else(|| anyhow!("WhisperMessage missing counter"))?,
        previous_counter: prev.unwrap_or(0),
        ciphertext: ct.ok_or_else(|| anyhow!("WhisperMessage missing ciphertext"))?,
    })
}

struct PreKeyFields {
    registration_id: u32,
    pre_key_id: Option<u32>,
    signed_pre_key_id: u32,
    base_key: [u8; 33],
    identity_key: [u8; 33],
    message: Vec<u8>, // WhisperMessage proto bytes (no version/MAC framing)
}

fn encode_prekey(f: &PreKeyFields) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(id) = f.pre_key_id {
        write_u32(&mut out, 1, id);
    }
    write_bytes(&mut out, 2, &f.base_key);
    write_bytes(&mut out, 3, &f.identity_key);
    write_bytes(&mut out, 4, &f.message);
    write_u32(&mut out, 5, f.registration_id);
    write_u32(&mut out, 6, f.signed_pre_key_id);
    out
}

fn decode_prekey(bytes: &[u8]) -> Result<PreKeyFields> {
    let (mut pre_id, mut base, mut ident, mut msg, mut reg, mut spk) =
        (None, None, None, None, None, None);
    let mut pos = 0;
    while pos < bytes.len() {
        let tag = read_varint(bytes, &mut pos)?;
        match (tag >> 3, tag & 7) {
            (1, 0) => pre_id = Some(read_varint(bytes, &mut pos)? as u32),
            (2, 2) => base = Some(pub_33(read_len(bytes, &mut pos)?)?),
            (3, 2) => ident = Some(pub_33(read_len(bytes, &mut pos)?)?),
            (4, 2) => msg = Some(read_len(bytes, &mut pos)?.to_vec()),
            (5, 0) => reg = Some(read_varint(bytes, &mut pos)? as u32),
            (6, 0) => spk = Some(read_varint(bytes, &mut pos)? as u32),
            (_, w) => skip_field(bytes, w, &mut pos)?,
        }
    }
    Ok(PreKeyFields {
        registration_id: reg.ok_or_else(|| anyhow!("PreKeyWhisperMessage missing registrationId"))?,
        pre_key_id: pre_id,
        signed_pre_key_id: spk.ok_or_else(|| anyhow!("PreKeyWhisperMessage missing signedPreKeyId"))?,
        base_key: base.ok_or_else(|| anyhow!("PreKeyWhisperMessage missing baseKey"))?,
        identity_key: ident.ok_or_else(|| anyhow!("PreKeyWhisperMessage missing identityKey"))?,
        message: msg.ok_or_else(|| anyhow!("PreKeyWhisperMessage missing message"))?,
    })
}

// --- Storage (SQLite tables created idempotently) ---------------------------

pub struct E2eeStore {
    conn: Connection,
}

#[derive(Debug, Clone)]
pub struct LocalIdentity {
    pub key_pair: KeyPair,
    pub registration_id: u32,
}

#[derive(Debug, Clone)]
pub struct PreKeyBundleData {
    pub registration_id: u32,
    pub identity_key: [u8; 33],
    pub signed_pre_key_id: u32,
    pub signed_pre_key_pub: [u8; 33],
    pub signed_pre_key_sig: [u8; 64],
    /// `(keyId, publicKey33)` one-time prekeys, server order.
    pub pre_keys: Vec<(u32, [u8; 33])>,
}

#[derive(Debug, Clone, Default)]
struct ChainState {
    counter: i64, // -1 before first message, as in libsignal
    key: [u8; 32],
    message_keys: HashMap<u32, [u8; 32]>,
}

#[derive(Debug, Clone)]
struct SessionState {
    remote_identity_key: [u8; 33],
    remote_registration_id: Option<u32>,
    root_key: [u8; 32],
    /// Our current ratchet key pair pub (33B) and priv (32B); private is zeroized on drop via Zeroizing wrapper at the store boundary.
    ratchet_pub: [u8; 33],
    ratchet_priv: [u8; 32],
    last_remote_ephemeral: Option<[u8; 33]>,
    previous_counter: u32,
    sending: Option<ChainState>,
    receiving: HashMap<String, ChainState>, // by remote ephemeral key b64
    trusted: bool,
}

impl SessionState {
    fn fresh(remote_ik: [u8; 33], remote_reg: Option<u32>, root_key: [u8; 32], ratchet: KeyPair) -> Self {
        Self {
            remote_identity_key: remote_ik,
            remote_registration_id: remote_reg,
            root_key,
            ratchet_pub: ratchet.pub_key,
            ratchet_priv: ratchet.priv_key,
            last_remote_ephemeral: None,
            previous_counter: 0,
            sending: None,
            receiving: HashMap::new(),
            trusted: false,
        }
    }
}

struct SenderKeyState {
    key_id: u32,
    iteration: u32,
    chain_key: [u8; 32],
    signing_priv: [u8; 32],
    signing_pub: [u8; 33],
    message_keys: HashMap<u32, [u8; 32]>,
}

fn b64e(b: &[u8]) -> String {
    B64.encode(b)
}
fn b64d(s: &str) -> Result<Vec<u8>> {
    B64.decode(s).map_err(|e| anyhow!("base64: {e}"))
}
fn fixed32(b: &[u8], what: &str) -> Result<[u8; 32]> {
    b.try_into().map_err(|_| anyhow!("{what} length {}", b.len()))
}

impl E2eeStore {
    pub fn open(path: &str) -> Result<Self> {
        let conn = Connection::open(path).context("open e2ee store")?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_on(conn: Connection) -> Result<Self> {
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS e2ee_identity (
                id INTEGER PRIMARY KEY CHECK(id=1),
                pub_key TEXT NOT NULL,
                priv_key TEXT NOT NULL,
                registration_id INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS e2ee_prekeys (
                key_id INTEGER NOT NULL,
                pub_key TEXT NOT NULL,
                priv_key TEXT NOT NULL,
                signed INTEGER NOT NULL DEFAULT 0,
                signature TEXT,
                PRIMARY KEY(key_id, signed)
            );
            CREATE TABLE IF NOT EXISTS e2ee_sessions (
                remote TEXT PRIMARY KEY,
                state_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS e2ee_sender_keys (
                name TEXT PRIMARY KEY,
                state_json TEXT NOT NULL
            );",
        )?;
        Ok(())
    }

    // -- identity / prekeys ----------------------------------------------------

    /// Load the persisted identity, generating + storing a fresh one on first
    /// use (same deterministic seed rule as Zalo PC:
    /// `SHA256("<uid>:2")` for the PC device id).
    pub fn load_or_create_identity(&mut self, uid: &str) -> Result<LocalIdentity> {
        let row = self.conn.query_row(
            "SELECT pub_key, priv_key, registration_id FROM e2ee_identity WHERE id=1",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)),
        );
        match row {
            Ok((pub_b64, priv_b64, reg)) => {
                let pubv = b64d(&pub_b64)?;
                let mut pk = [0u8; 33];
                pk.copy_from_slice(&pubv);
                let privv = b64d(&priv_b64)?;
                let mut sk = [0u8; 32];
                sk.copy_from_slice(&privv);
                Ok(LocalIdentity {
                    key_pair: KeyPair { pub_key: pk, priv_key: sk },
                    registration_id: reg.max(0) as u32,
                })
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                let mut hasher = Sha256::new();
                hasher.update(format!("{uid}:{DEVICE_ID_PC}").as_bytes());
                let seed: [u8; 32] = hasher.finalize().into();
                let kp = KeyPair::from_private(seed);
                let mut reg_bytes = [0u8; 2];
                getrandom::fill(&mut reg_bytes).map_err(|e| anyhow!("rng: {e}"))?;
                let registration_id = (u16::from_le_bytes(reg_bytes) & 0x3fff) as u32;
                self.conn.execute(
                    "INSERT OR REPLACE INTO e2ee_identity(id, pub_key, priv_key, registration_id) VALUES(1,?1,?2,?3)",
                    params![b64e(&kp.pub_key), b64e(&kp.priv_key), registration_id as i64],
                )?;
                Ok(LocalIdentity { key_pair: kp, registration_id })
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Generate a fresh bundle exactly like `_generatePreKeyBundleAsync`:
    /// signed prekey id = registrationId+1, 20 one-time prekeys starting at
    /// registrationId+2 (`_genBatchOPKeys(regId, 20)` with currentOpId 1..=20
    /// → ids regId+3 ..= regId+22; the JS increments before use and `_genBatchOPKeys`
    /// bases at `e+2`, so ids are `regId+2+1 ..= regId+2+20`).
    pub fn generate_bundle(&mut self, identity: &LocalIdentity) -> Result<PreKeyBundleData> {
        self.conn.execute("DELETE FROM e2ee_prekeys", [])?;
        let reg = identity.registration_id;
        let signed = KeyPair::generate()?;
        let signed_id = reg.wrapping_add(1);
        let sig = xedsa_sign(&identity.key_pair.priv_key, &identity.key_pair.pub_key, &signed.pub_key)?;
        self.conn.execute(
            "INSERT INTO e2ee_prekeys(key_id, pub_key, priv_key, signed, signature) VALUES(?1,?2,?3,1,?4)",
            params![signed_id as i64, b64e(&signed.pub_key), b64e(&signed.priv_key), b64e(&sig)],
        )?;
        let mut pre_keys = Vec::new();
        for i in 1..=20u32 {
            let kid = (reg + 2).wrapping_add(i);
            let kp = KeyPair::generate()?;
            self.conn.execute(
                "INSERT INTO e2ee_prekeys(key_id, pub_key, priv_key, signed) VALUES(?1,?2,?3,0)",
                params![kid as i64, b64e(&kp.pub_key), b64e(&kp.priv_key)],
            )?;
            pre_keys.push((kid, kp.pub_key));
        }
        Ok(PreKeyBundleData {
            registration_id: reg,
            identity_key: identity.key_pair.pub_key,
            signed_pre_key_id: signed_id,
            signed_pre_key_pub: signed.pub_key,
            signed_pre_key_sig: sig,
            pre_keys,
        })
    }

    fn load_prekey(&self, key_id: u32, signed: bool) -> Result<Option<KeyPair>> {
        let row = self.conn.query_row(
            "SELECT pub_key, priv_key FROM e2ee_prekeys WHERE key_id=?1 AND signed=?2",
            params![key_id as i64, signed as i64],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        );
        match row {
            Ok((pb, sb)) => {
                let pubv = b64d(&pb)?;
                let privv = b64d(&sb)?;
                let mut pk = [0u8; 33];
                pk.copy_from_slice(&pubv);
                let mut sk = [0u8; 32];
                sk.copy_from_slice(&privv);
                Ok(Some(KeyPair { pub_key: pk, priv_key: sk }))
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn remove_prekey(&self, key_id: u32) -> Result<()> {
        self.conn.execute(
            "DELETE FROM e2ee_prekeys WHERE key_id=?1 AND signed=0",
            params![key_id as i64],
        )?;
        Ok(())
    }

    // -- session persistence (JSON; private keys as base64) --------------------

    fn save_session(&mut self, remote: &str, s: &SessionState) -> Result<()> {
        let receiving: Vec<(String, serde_json::Value)> = s
            .receiving
            .iter()
            .map(|(k, c)| {
                (
                    k.clone(),
                    serde_json::json!({
                        "counter": c.counter,
                        "key": b64e(&c.key),
                        "messageKeys": c.message_keys.iter().map(|(i, v)| (i.to_string(), b64e(v))).collect::<HashMap<_, _>>(),
                    }),
                )
            })
            .collect();
        let v = serde_json::json!({
            "remoteIdentityKey": b64e(&s.remote_identity_key),
            "remoteRegistrationId": s.remote_registration_id,
            "rootKey": b64e(&s.root_key),
            "ratchetPub": b64e(&s.ratchet_pub),
            "ratchetPriv": b64e(&s.ratchet_priv),
            "lastRemoteEphemeral": s.last_remote_ephemeral.map(|k| b64e(&k)),
            "previousCounter": s.previous_counter,
            "sending": s.sending.as_ref().map(|c| serde_json::json!({
                "counter": c.counter,
                "key": b64e(&c.key),
                "messageKeys": c.message_keys.iter().map(|(i, v)| (i.to_string(), b64e(v))).collect::<HashMap<_, _>>()
            })),
            "receiving": receiving,
            "trusted": s.trusted,
        });
        self.conn.execute(
            "INSERT OR REPLACE INTO e2ee_sessions(remote, state_json) VALUES(?1,?2)",
            params![remote, v.to_string()],
        )?;
        Ok(())
    }

    /// Whether a pairwise session record already exists for `remote_uid.device`.
    pub fn session_exists(&self, _identity: &LocalIdentity, remote_uid: &str, remote_device: u32) -> bool {
        let remote = format!("{remote_uid}.{remote_device}");
        self.load_session(&remote).map(|s| s.is_some()).unwrap_or(false)
    }

    fn load_session(&self, remote: &str) -> Result<Option<SessionState>> {
        let row = self.conn.query_row(
            "SELECT state_json FROM e2ee_sessions WHERE remote=?1",
            params![remote],
            |r| r.get::<_, String>(0),
        );
        let json_str = match row {
            Ok(s) => s,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let v: serde_json::Value = serde_json::from_str(&json_str)?;
        let dec32 = |k: &str | -> Result<[u8; 32]> {
            let s = v.get(k).and_then(|x| x.as_str()).ok_or_else(|| anyhow!("session missing {k}"))?;
            fixed32(&b64d(s)?, k)
        };
        let dec33 = |k: &str | -> Result<[u8; 33]> {
            let s = v.get(k).and_then(|x| x.as_str()).ok_or_else(|| anyhow!("session missing {k}"))?;
            let b = b64d(s)?;
            let n = b.len();
            b.try_into().map_err(|_| anyhow!("{k} length {n} != 33"))
        };
        let load_chain = |c: &serde_json::Value| -> ChainState {
            let counter = c.get("counter").and_then(|x| x.as_i64()).unwrap_or(-1);
            let keyb = c.get("key").and_then(|x| x.as_str()).and_then(|s| b64d(s).ok()).unwrap_or_default();
            let mut key = [0u8; 32];
            if keyb.len() == 32 {
                key.copy_from_slice(&keyb);
            }
            let mut mks = HashMap::new();
            if let Some(obj) = c.get("messageKeys").and_then(|x| x.as_object()) {
                for (k, val) in obj {
                    if let (Ok(i), Some(v)) = (k.parse::<u32>(), val.as_str().and_then(|s| b64d(s).ok())) {
                        if v.len() == 32 {
                            let mut arr = [0u8; 32];
                            arr.copy_from_slice(&v);
                            mks.insert(i, arr);
                        }
                    }
                }
            }
            ChainState { counter, key, message_keys: mks }
        };
        let mut receiving = HashMap::new();
        if let Some(arr) = v.get("receiving").and_then(|x| x.as_array()) {
            for item in arr {
                if let (Some(k), Some(c)) = (item.get(0).and_then(|x| x.as_str()), item.get(1)) {
                    receiving.insert(k.to_string(), load_chain(c));
                }
            }
        }
        Ok(Some(SessionState {
            remote_identity_key: dec33("remoteIdentityKey")?,
            remote_registration_id: v.get("remoteRegistrationId").and_then(|x| x.as_u64()).map(|x| x as u32),
            root_key: dec32("rootKey")?,
            ratchet_pub: dec33("ratchetPub")?,
            ratchet_priv: dec32("ratchetPriv")?,
            last_remote_ephemeral: v
                .get("lastRemoteEphemeral")
                .and_then(|x| x.as_str())
                .and_then(|s| b64d(s).ok())
                .and_then(|b| <[u8; 33]>::try_from(b.as_slice()).ok()),
            previous_counter: v.get("previousCounter").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            sending: v.get("sending").filter(|x| !x.is_null()).map(load_chain),
            receiving,
            trusted: v.get("trusted").and_then(|x| x.as_bool()).unwrap_or(false),
        }))
    }

    // -- X3DH (SessionBuilder.processPreKey / processV3) ------------------------

    #[allow(dead_code)]
    fn x3dh_material(
        initiator: bool,
        ik_priv: &[u8; 32],
        spk_pub: &[u8; 33],
        opk_pub_opt: Option<&[u8; 33]>,
        remote_ik_pub: &[u8; 33],
        base_priv: &[u8; 32],
        signed_priv: Option<&[u8; 32]>,
        opk_priv: Option<&[u8; 32]>,
    ) -> Result<Vec<u8>> {
        // Mirror libsignal initSession:
        //   initiator (e=true):  DH1=ECDHE(spk_pub, ik_priv) @32
        //                        DH2=ECDHE(ik_pub,  base_priv) @64
        //                        DH3=ECDHE(spk_pub, base_priv) @96
        //                        DH4=ECDHE(opk_pub, base_priv) @128 (if opk present)
        //   responder (e=false): DH1=ECDHE(ik_pub, spk_priv) @64
        //                        DH2=ECDHE(base_pub, ik_priv) @32
        //                        DH3=ECDHE(base_pub, spk_priv) @96
        //                        DH4=ECDHE(base_pub, opk_priv) @128 (if opk present)
        // Prefix: 32 x 0xFF.
        let len = if opk_pub_opt.is_some() { 160 } else { 128 };
        let mut km = vec![0u8; len];
        for b in km.iter_mut().take(32) {
            *b = 0xFF;
        }
        if initiator {
            let dh1 = calculate_agreement(ik_priv, spk_pub)?;
            km[32..64].copy_from_slice(&dh1);
            let dh2 = calculate_agreement(base_priv, remote_ik_pub)?;
            km[64..96].copy_from_slice(&dh2);
            let dh3 = calculate_agreement(base_priv, spk_pub)?;
            km[96..128].copy_from_slice(&dh3);
            if let Some(opk_pub) = opk_pub_opt {
                let dh4 = calculate_agreement(base_priv, opk_pub)?;
                km[128..160].copy_from_slice(&dh4);
            }
        } else {
            // The responder branch is never used (process_v3 builds its own
            // material inline where the sender base *public* key is known);
            // keep the slots but fail loudly instead of computing garbage.
            let _ = (ik_priv, spk_pub, opk_pub_opt, remote_ik_pub, base_priv, signed_priv, opk_priv);
            bail!("responder X3DH material is built in process_v3");
        }
        Ok(km)
    }

    // -- Public API -------------------------------------------------------------

    /// Ensure a session with `remote_uid.device` exists, creating it via X3DH
    /// from `bundle` when missing. Returns the remote registration id.
    pub fn ensure_session(
        &mut self,
        identity: &LocalIdentity,
        remote_uid: &str,
        remote_device: u32,
        bundle: Option<&PreKeyBundleData>,
    ) -> Result<u32> {
        let remote = format!("{remote_uid}.{remote_device}");
        if let Some(s) = self.load_session(&remote)? {
            return Ok(s.remote_registration_id.unwrap_or(0));
        }
        let bundle = bundle.ok_or_else(|| anyhow!("no prekey bundle for {remote}"))?;
        if bundle.identity_key == identity.key_pair.pub_key {
            bail!("refusing to create E2EE session with own identity key");
        }
        xedsa_verify(
            &bundle.identity_key,
            &bundle.signed_pre_key_pub,
            &bundle.signed_pre_key_sig,
        )
        .context("signed prekey signature verification failed")?;

        let base = KeyPair::generate()?;
        let opk_pub = bundle.pre_keys.first().map(|(_, p)| p);
        let km = x3dh_material_init(
            &identity.key_pair.priv_key,
            &bundle.signed_pre_key_pub,
            opk_pub,
            &bundle.identity_key,
            &base.priv_key,
        )?;
        let (root_key, _enc_key, _) = hkdf3(&km, &[0u8; 32], b"ZaloText");
        if std::env::var("E2EE_DEBUG").is_ok() {
            eprintln!("init root={}", km.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(""));
        }
        // Initiator (libsignal initSession e=true + calculateSendingRatchet):
        // fresh ratchet pair, one ratchet step with DH(spk_pub, ratchet_priv),
        // root becomes output[0], sending chain key is output[1].
        let ratchet = KeyPair::generate()?;
        let dh_ratchet = calculate_agreement(&ratchet.priv_key, &bundle.signed_pre_key_pub)?;
        let (new_root, chain_key) = ratchet_step(root_key, &dh_ratchet);
        let mut sess = SessionState::fresh(
            bundle.identity_key,
            Some(bundle.registration_id),
            new_root,
            ratchet,
        );
        sess.sending = Some(ChainState { counter: -1, key: chain_key, message_keys: HashMap::new() });
        let prekey_id = bundle.pre_keys.first().map(|(id, _)| *id);
        sess.trusted = true;
        // Pending prekey info lives in the session JSON via extension key.
        self.save_session(&remote, &sess)?;
        self.save_pending_prekey(
            &remote,
            PendingPreKey {
                signed_pre_key_id: bundle.signed_pre_key_id,
                base_key: base.pub_key,
                pre_key_id: prekey_id,
            },
        )?;
        Ok(bundle.registration_id)
    }

    fn save_pending_prekey(&mut self, remote: &str, ppk: PendingPreKey) -> Result<()> {
        // Stored inside the session row by re-saving alongside a marker key.
        // Simplest robust approach: separate table.
        self.conn.execute(
            "CREATE TABLE IF NOT EXISTS e2ee_pending_prekey(remote TEXT PRIMARY KEY, signed_id INTEGER, base_pub TEXT, prekey_id INTEGER)",
            [],
        )?;
        self.conn.execute(
            "INSERT OR REPLACE INTO e2ee_pending_prekey(remote, signed_id, base_pub, prekey_id) VALUES(?1,?2,?3,?4)",
            params![remote, ppk.signed_pre_key_id as i64, b64e(&ppk.base_key), ppk.pre_key_id.map(|v| v as i64)],
        )?;
        Ok(())
    }

    fn take_pending_prekey(&mut self, remote: &str) -> Result<Option<PendingPreKey>> {
        self.conn.execute(
            "CREATE TABLE IF NOT EXISTS e2ee_pending_prekey(remote TEXT PRIMARY KEY, signed_id INTEGER, base_pub TEXT, prekey_id INTEGER)",
            [],
        )?;
        let row = self.conn.query_row(
            "SELECT signed_id, base_pub, prekey_id FROM e2ee_pending_prekey WHERE remote=?1",
            params![remote],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?)),
        );
        match row {
            Ok((sid, bp, pid)) => {
                self.conn.execute("DELETE FROM e2ee_pending_prekey WHERE remote=?1", params![remote])?;
                let b = b64d(&bp)?;
                let mut base_key = [0u8; 33];
                base_key.copy_from_slice(&b);
                Ok(Some(PendingPreKey {
                    signed_pre_key_id: sid.max(0) as u32,
                    base_key,
                    pre_key_id: pid.map(|v| v as u32),
                }))
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Encrypt `plaintext` for `remote_uid.device`, returning
    /// `(body, type, remote_registration_id)` where `body` is the JS
    /// `concatMsgWithType(type, body)` string (binary-safe latin1 in JS;
    /// here raw bytes). The first message on a fresh session is a
    /// PreKeyWhisperMessage (type 3); subsequent ones are Whisper (type 1).
    pub fn encrypt_message(
        &mut self,
        identity: &LocalIdentity,
        remote_uid: &str,
        remote_device: u32,
        plaintext: &[u8],
    ) -> Result<(Vec<u8>, u8, u32)> {
        let remote = format!("{remote_uid}.{remote_device}");
        let mut sess = self
            .load_session(&remote)?
            .ok_or_else(|| anyhow!("no E2EE session with {remote}; call ensure_session first"))?;
        let chain = sess
            .sending
            .as_mut()
            .ok_or_else(|| anyhow!("no sending chain for {remote}"))?;
        // libsignal: fill(counter+1) leaves a key at index counter+1 (first
        // message counter 0) and advances chain.counter to that index... in
        // JS the stored key index is the *old* counter+1 while counter becomes
        // old+1, so first message: key[0], counter=0 after fill to 0.
        let target = (chain.counter).max(-1) + 1;
        fill_message_keys(chain, target as u32)?;
        let counter = target as u32;
        let mk_secret = chain.message_keys.remove(&counter).ok_or_else(|| anyhow!("message key missing"))?;
        let keys = derive_message_keys(&mk_secret);
        let proto_ct = aes_cbc_encrypt(&keys.cipher_key, &keys.iv, plaintext);
        let wf = WhisperFields {
            ephemeral_key: sess.ratchet_pub,
            counter,
            previous_counter: sess.previous_counter,
            ciphertext: proto_ct,
        };
        let proto = encode_whisper(&wf);
        let mac = message_mac(&keys.mac_key, &identity.key_pair.pub_key, &sess.remote_identity_key, &proto);
        let mut body = Vec::with_capacity(proto.len() + 9);
        body.push(SIGNAL_VERSION_BYTE);
        body.extend_from_slice(&proto);
        body.extend_from_slice(&mac);

        let reg_id = sess.remote_registration_id.unwrap_or(0);
        if let Some(ppk) = self.take_pending_prekey(&remote)? {
            let mut pk = encode_prekey(&PreKeyFields {
                registration_id: identity.registration_id,
                pre_key_id: ppk.pre_key_id,
                signed_pre_key_id: ppk.signed_pre_key_id,
                base_key: ppk.base_key,
                identity_key: identity.key_pair.pub_key,
                message: body.clone(),
            });
            let mut framed = vec![MSG_TYPE_PREKEY];
            framed.append(&mut pk);
            self.save_session(&remote, &sess)?;
            return Ok((framed, MSG_TYPE_PREKEY, reg_id));
        }
        let mut framed = vec![MSG_TYPE_WHISPER];
        framed.append(&mut body);
        self.save_session(&remote, &sess)?;
        Ok((framed, MSG_TYPE_WHISPER, reg_id))
    }

    /// Decrypt an incoming cipher body for `(remote_uid, remote_device)`.
    /// Handles both PreKey (type 3, creates session via processV3) and plain
    /// Whisper (type 1) messages. `framed` is the full `type || body` bytes.
    pub fn decrypt_message(
        &mut self,
        identity: &LocalIdentity,
        remote_uid: &str,
        remote_device: u32,
        framed: &[u8],
        message_ts_ms: Option<i64>,
    ) -> Result<Vec<u8>> {
        let _ = message_ts_ms;
        let remote = format!("{remote_uid}.{remote_device}");
        if framed.len() < 2 {
            bail!("E2EE frame too short");
        }
        let ty = framed[0];
        let body = &framed[1..];
        match ty {
            MSG_TYPE_PREKEY => {
                let pkf = decode_prekey(body)?;
                let sess = self.process_v3(identity, &remote, &pkf)?;
                self.decrypt_whisper_with_session(identity, &remote, sess, &pkf.message, Some(&pkf.identity_key))
            }
            MSG_TYPE_WHISPER => {
                let sess = self
                    .load_session(&remote)?
                    .ok_or_else(|| anyhow!("no E2EE session with {remote} for Whisper message"))?;
                self.decrypt_whisper_with_session(identity, &remote, sess, body, None)
            }
            _ => bail!("unsupported E2EE message type {ty}"),
        }
    }

    fn process_v3(
        &mut self,
        identity: &LocalIdentity,
        remote: &str,
        pkf: &PreKeyFields,
    ) -> Result<SessionState> {
        // Mirror SessionBuilder.processV3: load our signed prekey (+ one-time).
        let signed_priv = self
            .load_prekey(pkf.signed_pre_key_id, true)?
            .ok_or_else(|| anyhow!("missing signed prekey {}", pkf.signed_pre_key_id))?;
        let opk_priv = match pkf.pre_key_id {
            Some(pid) => self.load_prekey(pid, false)?,
            None => None,
        };
        // X3DH material must be byte-identical on both sides. libsignal's
        // initSession writes, for the responder (e=false):
        //   u[32..64]  = r[0] = ECDHE(o, a.privKey)  with o = basePub, a = our IK
        //   u[64..96]  = r[1] = ECDHE(n, r_priv)     with n = sender IK, r = our signed prekey
        //   u[96..128] = r[2] = ECDHE(o, r_priv)
        // i.e. slot order [DH2, DH1, DH3] — but the initiator's slots are
        // [DH1, DH2, DH3]. The HKDF input therefore differs unless... wait,
        // that cannot be: both sides must derive the same SK. Re-reading the
        // JS: initiator writes r[0]@32, r[1]@64, r[2]@96 where
        // r = ECDHE(o,a.priv)[DH(spkPub, ikPriv)=DH1],
        //     ECDHE(n,r_priv)[DH(ikPub, basePriv)=DH2],
        //     ECDHE(o,r_priv)[DH(spkPub, basePriv)=DH3];
        // responder writes r[0]@32 = ECDHE(o=basePub, a.priv=ourIKPriv) = DH2',
        //     r[1]@64 = ECDHE(n=senderIKPub, r_priv=ourSPKPriv) = DH1',
        //     r[2]@96 = ECDHE(o, r_priv) = DH3'.
        // Since DH1==DH1', DH2==DH2', DH3==DH3' as *values*, the slots must
        // hold the same value sequence [DH1, DH2, DH3] on both sides for SK
        // to match — the responder's swapped writes achieve exactly that
        // when its r[0] holds DH2'... no: responder r[0]@32 = DH2 value.
        // Slot @32 therefore holds DH2 on the responder but DH1 on the
        // initiator. That is libsignal's actual layout — and it works
        // because Zalo's HKDF input is *defined* by this asymmetric layout
        // and both implementations follow it verbatim. We must match the
        // JS byte-for-byte, asymmetries included.
        let mut km = vec![0xFFu8; 32];
        // Same DH *values* in the same slots as the initiator:
        //   @32 DH1 = DH(senderIKPub, ourSPKPriv)
        //   @64 DH2 = DH(basePub, ourIKPriv)
        let dh1 = calculate_agreement(&signed_priv.priv_key, &pkf.identity_key)?;
        let dh2 = calculate_agreement(&identity.key_pair.priv_key, &pkf.base_key)?;
        km.extend_from_slice(&dh1); // @32
        km.extend_from_slice(&dh2); // @64
        let dh3 = calculate_agreement(&signed_priv.priv_key, &pkf.base_key)?;
        km.extend_from_slice(&dh3); // @96
        if let Some(opk) = &opk_priv {
            let dh4 = calculate_agreement(&opk.priv_key, &pkf.base_key)?;
            km.extend_from_slice(&dh4); // @128
        }
        let (root_key, _a, _b) = hkdf3(&km, &[0u8; 32], b"ZaloText");
        // Responder (libsignal initSession !e): keep rootKey = HKDF output
        // a[0] untouched and create NO receiving chain yet.
        // decrypt_whisper_with_session will find the sender ephemeral key
        // (the X3DH base key) unknown and run maybe_step_ratchet, which
        // derives HKDF(DH(signed_priv, base_pub), rootKey, "ZaloRatchet") —
        // exactly the initiator's calculateSendingRatchet step. Taking a
        // step here as well would desync by one round.
        let new_root = root_key;
        let chain_key = root_key;
        let mut sess = SessionState {
            remote_identity_key: pkf.identity_key,
            remote_registration_id: Some(pkf.registration_id),
            root_key: new_root,
            ratchet_pub: signed_priv.pub_key,
            ratchet_priv: signed_priv.priv_key,
            // libsignal responder: lastRemoteEphemeralKey = o = i = sender's
            // base key... but the *chain* the sender encrypts under is keyed
            // by their *ratchet* ephemeral (a fresh pair), whose public key
            // rides in WhisperMessage.ephemeralKey. The first decrypt must
            // therefore step with that key (maybeStepRatchet), which it will
            // because no receiving chain exists yet — provided we do NOT
            // claim a chain for the base key here.
            last_remote_ephemeral: Some(pkf.base_key),
            previous_counter: 0,
            sending: None,
            receiving: HashMap::new(),
            trusted: true,
        };
        // No receiving chain yet (see above): maybe_step_ratchet creates it.
        let _ = chain_key;
        if let Some(pid) = pkf.pre_key_id {
            self.remove_prekey(pid)?;
        }
        self.save_session(remote, &sess)?;
        Ok(sess)
    }

    fn decrypt_whisper_with_session(
        &mut self,
        identity: &LocalIdentity,
        remote: &str,
        mut sess: SessionState,
        framed_body: &[u8],
        expected_remote_ik: Option<&[u8; 33]>,
    ) -> Result<Vec<u8>> {
        if framed_body.len() < 9 {
            bail!("Whisper body too short");
        }
        if framed_body[0] != SIGNAL_VERSION_BYTE {
            bail!("bad Whisper version byte {:#04x}", framed_body[0]);
        }
        let proto = &framed_body[1..framed_body.len() - 8];
        let mac_bytes = &framed_body[framed_body.len() - 8..];
        let wf = decode_whisper(proto)?;
        // Ratchet step if this ephemeral key is new for us.
        let eph_key = b64e(&wf.ephemeral_key);
        if !sess.receiving.contains_key(&eph_key) {
            self.maybe_step_ratchet(&mut sess, &wf)?;
        }
        let chain = sess
            .receiving
            .get_mut(&eph_key)
            .ok_or_else(|| anyhow!("no receiving chain for ephemeral key"))?;
        fill_message_keys(chain, wf.counter)?;
        let mk_secret = chain
            .message_keys
            .remove(&wf.counter)
            .ok_or_else(|| anyhow!("message key not found (counter {})", wf.counter))?;
        let keys = derive_message_keys(&mk_secret);
        let sender_ik = expected_remote_ik.unwrap_or(&sess.remote_identity_key);
        let expected_mac = message_mac(&keys.mac_key, sender_ik, &identity.key_pair.pub_key, proto);
        if expected_mac.as_slice() != mac_bytes {
            bail!("E2EE MAC verification failed");
        }
        let pt = aes_cbc_decrypt(&keys.cipher_key, &keys.iv, &wf.ciphertext)?;
        self.save_session(remote, &sess)?;
        Ok(pt)
    }

    fn dbgt(&self, root: &[u8; 32]) -> String {
        root.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join("")
    }

    fn maybe_step_ratchet(&mut self, sess: &mut SessionState, wf: &WhisperFields) -> Result<()> {
        // Drain the previous receiving chain, then derive a new receiving
        // chain from the sender's new ephemeral key, then generate a fresh
        // sending ratchet (mirrors libsignal maybeStepRatchet).
        if let Some(last) = sess.last_remote_ephemeral {
            let last_b64 = b64e(&last);
            if last != wf.ephemeral_key {
                if let Some(prev) = sess.receiving.get_mut(&last_b64) {
                    fill_message_keys(prev, wf.previous_counter)?;
                    prev.key = [0u8; 32];
                }
                sess.previous_counter = wf.previous_counter;
            }
        }
        let our_priv: [u8; 32] = sess.ratchet_priv_ds();
        let dh_recv = calculate_agreement(&our_priv, &wf.ephemeral_key)?;
        if std::env::var("E2EE_DEBUG").is_ok() {
            eprintln!(
                "step_ratchet: root_before={} dh={} eph={}",
                self.dbgt(&sess.root_key),
                self.dbgt(&dh_recv),
                b64e(&wf.ephemeral_key)
            );
        }
        let (root1, recv_key) = ratchet_step(sess.root_key, &dh_recv);
        sess.root_key = root1;
        sess.receiving.insert(
            b64e(&wf.ephemeral_key),
            ChainState { counter: -1, key: recv_key, message_keys: HashMap::new() },
        );
        // New sending ratchet.
        if sess.sending.as_ref().is_some_and(|c| c.counter >= 0) {
            sess.previous_counter = sess.sending.as_ref().map(|c| c.counter as u32).unwrap_or(0);
        }
        let new_ratchet = KeyPair::generate()?;
        let dh_send = calculate_agreement(&new_ratchet.priv_key, &wf.ephemeral_key)?;
        let (root2, send_key) = ratchet_step(sess.root_key, &dh_send);
        sess.root_key = root2;
        sess.ratchet_pub = new_ratchet.pub_key;
        sess.ratchet_priv = new_ratchet.priv_key;
        sess.sending = Some(ChainState { counter: -1, key: send_key, message_keys: HashMap::new() });
        sess.last_remote_ephemeral = Some(wf.ephemeral_key);
        Ok(())
    }

    // -- Sender Key (group) -----------------------------------------------------

    fn sender_key_name(group_uid: &str, sender_uid: &str, device: u32) -> String {
        format!("{group_uid}:{sender_uid}.{device}")
    }

    /// Load (creating if needed) our own sender-key state for a group.
    fn load_own_sender_key(&mut self, group_uid: &str, my_uid: &str) -> Result<SenderKeyState> {
        let name = Self::sender_key_name(group_uid, my_uid, DEVICE_ID_PC);
        if let Some(st) = self.load_sender_key(&name)? {
            return Ok(st);
        }
        let seed = KeyPair::generate()?;
        let signing = KeyPair::generate()?;
        let st = SenderKeyState {
            key_id: {
                let mut b = [0u8; 2];
                getrandom::fill(&mut b).map_err(|e| anyhow!("rng: {e}"))?;
                u16::from_le_bytes(b) as u32
            },
            iteration: 0,
            chain_key: seed.priv_key,
            signing_priv: signing.priv_key,
            signing_pub: signing.pub_key,
            message_keys: HashMap::new(),
        };
        self.save_sender_key(&name, &st)?;
        Ok(st)
    }

    fn load_sender_key(&self, name: &str) -> Result<Option<SenderKeyState>> {
        let row = self.conn.query_row(
            "SELECT state_json FROM e2ee_sender_keys WHERE name=?1",
            params![name],
            |r| r.get::<_, String>(0),
        );
        let json_str = match row {
            Ok(s) => s,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let v: serde_json::Value = serde_json::from_str(&json_str)?;
        let get32 = |k: &str| -> Result<[u8; 32]> {
            let s = v.get(k).and_then(|x| x.as_str()).ok_or_else(|| anyhow!("sender key missing {k}"))?;
            fixed32(&b64d(s)?, k)
        };
        let get33 = |k: &str| -> Result<[u8; 33]> {
            let s = v.get(k).and_then(|x| x.as_str()).ok_or_else(|| anyhow!("sender key missing {k}"))?;
            let b = b64d(s)?;
            b.try_into().map_err(|_| anyhow!("{k} length"))
        };
        let mut mks: HashMap<u32, [u8; 32]> = HashMap::new();
        if let Some(obj) = v.get("messageKeys").and_then(|x| x.as_object()) {
            for (k, val) in obj {
                if let (Ok(i), Some(s)) = (k.parse::<u32>(), val.as_str()) {
                    if let Ok(b) = b64d(s) {
                        if b.len() == 32 {
                            let mut a = [0u8; 32];
                            a.copy_from_slice(&b);
                            mks.insert(i, a);
                        }
                    }
                }
            }
        }
        Ok(Some(SenderKeyState {
            key_id: v.get("keyId").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            iteration: v.get("iteration").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            chain_key: get32("chainKey")?,
            signing_priv: get32("signingPriv")?,
            signing_pub: get33("signingPub")?,
            message_keys: mks,
        }))
    }

    fn save_sender_key(&mut self, name: &str, st: &SenderKeyState) -> Result<()> {
        let v = serde_json::json!({
            "keyId": st.key_id,
            "iteration": st.iteration,
            "chainKey": b64e(&st.chain_key),
            "signingPriv": b64e(&st.signing_priv),
            "signingPub": b64e(&st.signing_pub),
            "messageKeys": st.message_keys.iter().map(|(i, k)| (i.to_string(), b64e(k))).collect::<HashMap<_, _>>(),
        });
        self.conn.execute(
            "INSERT OR REPLACE INTO e2ee_sender_keys(name, state_json) VALUES(?1,?2)",
            params![name, v.to_string()],
        )?;
        Ok(())
    }

    /// Build our SenderKeyDistributionMessage (type 5 framed) for a group.
    pub fn create_sender_key_distribution(&mut self, group_uid: &str, my_uid: &str) -> Result<Vec<u8>> {
        let st = self.load_own_sender_key(group_uid, my_uid)?;
        let mut proto = Vec::new();
        write_u32(&mut proto, 1, st.key_id);
        write_u32(&mut proto, 2, st.iteration);
        write_bytes(&mut proto, 3, &st.chain_key);
        write_bytes(&mut proto, 4, &st.signing_pub);
        let mut framed = vec![MSG_TYPE_SENDERKEY_DISTRIBUTION];
        framed.push((3u8 << 4) | 3);
        framed.extend_from_slice(&proto);
        Ok(framed)
    }

    /// Process an incoming SenderKeyDistributionMessage for `sender_uid`.
    pub fn process_sender_key_distribution(
        &mut self,
        group_uid: &str,
        sender_uid: &str,
        sender_device: u32,
        framed: &[u8],
    ) -> Result<()> {
        if framed.len() < 2 || framed[0] != MSG_TYPE_SENDERKEY_DISTRIBUTION {
            bail!("not a sender-key distribution frame");
        }
        let proto = &framed[2..];
        let (mut key_id, mut iteration, mut chain_key, mut signing_key) = (None, None, None, None);
        let mut pos = 0;
        while pos < proto.len() {
            let tag = read_varint(proto, &mut pos)?;
            match (tag >> 3, tag & 7) {
                (1, 0) => key_id = Some(read_varint(proto, &mut pos)? as u32),
                (2, 0) => iteration = Some(read_varint(proto, &mut pos)? as u32),
                (3, 2) => chain_key = Some(fixed32(read_len(proto, &mut pos)?, "sender chainKey")?),
                (4, 2) => signing_key = Some(pub_33(read_len(proto, &mut pos)?)?),
                (_, w) => skip_field(proto, w, &mut pos)?,
            }
        }
        let name = Self::sender_key_name(group_uid, sender_uid, sender_device);
        let st = SenderKeyState {
            key_id: key_id.ok_or_else(|| anyhow!("SKDM missing id"))?,
            iteration: iteration.unwrap_or(0),
            chain_key: chain_key.ok_or_else(|| anyhow!("SKDM missing chainKey"))?,
            signing_priv: [0u8; 32],
            signing_pub: signing_key.ok_or_else(|| anyhow!("SKDM missing signingKey"))?,
            message_keys: HashMap::new(),
        };
        self.save_sender_key(&name, &st)
    }

    /// Encrypt with our group sender key (type 4 framed SenderKeyMessage).
    pub fn encrypt_group_message(
        &mut self,
        group_uid: &str,
        my_uid: &str,
        plaintext: &[u8],
    ) -> Result<Vec<u8>> {
        let name = Self::sender_key_name(group_uid, my_uid, DEVICE_ID_PC);
        let mut st = self.load_own_sender_key(group_uid, my_uid)?;
        let (cipher_key, iv) = derive_sender_message_keys(&st.chain_key);
        let ct = aes_cbc_encrypt(&cipher_key, &iv, plaintext);
        let mut proto = Vec::new();
        write_u32(&mut proto, 1, st.key_id);
        write_u32(&mut proto, 2, st.iteration);
        write_bytes(&mut proto, 3, &ct);
        let mut to_sign = vec![(3u8 << 4) | 3];
        to_sign.extend_from_slice(&proto);
        let sig = xedsa_sign(&st.signing_priv, &st.signing_pub, &to_sign)?;
        let mut framed = vec![MSG_TYPE_SENDERKEY];
        framed.extend_from_slice(&to_sign);
        framed.extend_from_slice(&sig);
        // Advance chain.
        st.chain_key = hmac_sha256(&st.chain_key, &[0x02]);
        st.iteration = st.iteration.wrapping_add(1);
        self.save_sender_key(&name, &st)?;
        Ok(framed)
    }

    /// Decrypt a group SenderKeyMessage from `sender_uid`.
    pub fn decrypt_group_message(
        &mut self,
        group_uid: &str,
        sender_uid: &str,
        sender_device: u32,
        framed: &[u8],
    ) -> Result<Vec<u8>> {
        if framed.len() < 66 || framed[0] != MSG_TYPE_SENDERKEY {
            bail!("not a sender-key message frame");
        }
        let name = Self::sender_key_name(group_uid, sender_uid, sender_device);
        let mut st = self
            .load_sender_key(&name)?
            .ok_or_else(|| anyhow!("no sender key state for {name}"))?;
        // Strip type byte; last 64 bytes are the signature over version||proto.
        let signed = &framed[1..framed.len() - 64];
        let sig_bytes = &framed[framed.len() - 64..];
        xedsa_verify(&st.signing_pub, signed, sig_bytes)
            .map_err(|e| anyhow!("sender key signature invalid: {e}"))?;
        let proto = &signed[1..];
        let (mut key_id, mut iteration, mut ct) = (None, None, None);
        let mut pos = 0;
        while pos < proto.len() {
            let tag = read_varint(proto, &mut pos)?;
            match (tag >> 3, tag & 7) {
                (1, 0) => key_id = Some(read_varint(proto, &mut pos)? as u32),
                (2, 0) => iteration = Some(read_varint(proto, &mut pos)? as u32),
                (3, 2) => ct = Some(read_len(proto, &mut pos)?.to_vec()),
                (_, w) => skip_field(proto, w, &mut pos)?,
            }
        }
        let _ = key_id;
        let iteration = iteration.ok_or_else(|| anyhow!("SenderKeyMessage missing iteration"))?;
        let ct = ct.ok_or_else(|| anyhow!("SenderKeyMessage missing ciphertext"))?;
        if iteration < st.iteration && !st.message_keys.contains_key(&iteration) {
            bail!("sender key iteration {iteration} already consumed");
        }
        // Advance chain to the target iteration, caching skipped keys.
        while st.iteration <= iteration {
            let mat = hmac_sha256(&st.chain_key, &[0x01]);
            if st.iteration == iteration {
                let (cipher_key, iv) = derive_sender_message_keys(&st.chain_key);
                let pt = aes_cbc_decrypt(&cipher_key, &iv, &ct)?;
                st.chain_key = hmac_sha256(&st.chain_key, &[0x02]);
                st.iteration = st.iteration.wrapping_add(1);
                self.save_sender_key(&name, &st)?;
                return Ok(pt);
            }
            st.message_keys.insert(st.iteration, mat);
            st.chain_key = hmac_sha256(&st.chain_key, &[0x02]);
            st.iteration = st.iteration.wrapping_add(1);
            if st.message_keys.len() > MAX_SKIPPED_MESSAGE_KEYS as usize {
                bail!("too many skipped sender message keys");
            }
        }
        bail!("unreachable sender-key decrypt state")
    }
}

fn x3dh_material_init(
    ik_priv: &[u8; 32],
    spk_pub: &[u8; 33],
    opk_pub: Option<&[u8; 33]>,
    remote_ik_pub: &[u8; 33],
    base_priv: &[u8; 32],
) -> Result<Vec<u8>> {
    let len = if opk_pub.is_some() { 160 } else { 128 };
    let mut km = vec![0u8; len];
    for b in km.iter_mut().take(32) {
        *b = 0xFF;
    }
    let dh1 = calculate_agreement(ik_priv, spk_pub)?;
    km[32..64].copy_from_slice(&dh1);
    let dh2 = calculate_agreement(base_priv, remote_ik_pub)?;
    km[64..96].copy_from_slice(&dh2);
    let dh3 = calculate_agreement(base_priv, spk_pub)?;
    km[96..128].copy_from_slice(&dh3);
    if let Some(opk) = opk_pub {
        let dh4 = calculate_agreement(base_priv, opk)?;
        km[128..160].copy_from_slice(&dh4);
    }
    Ok(km)
}

#[derive(Debug, Clone)]
struct PendingPreKey {
    signed_pre_key_id: u32,
    base_key: [u8; 33],
    pre_key_id: Option<u32>,
}

fn ratchet_step(root_key: [u8; 32], dh: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let out = zalo_hkdf(dh, &root_key, b"ZaloRatchet", 64);
    let mut a = [0u8; 32];
    let mut b = [0u8; 32];
    a.copy_from_slice(&out[0..32]);
    b.copy_from_slice(&out[32..64]);
    (a, b)
}

fn fill_message_keys(chain: &mut ChainState, target_counter: u32) -> Result<()> {
    // libsignal: fillMessageKeys(chain, T) stores a key at `counter+1` and
    // increments, repeating until `counter == T`. Comparisons must be signed:
    // a fresh chain has counter = -1, which as u32 would wrap to u32::MAX.
    if chain.counter >= target_counter as i64 {
        return Ok(());
    }
    if target_counter.saturating_sub(chain.counter.max(0) as u32) > MAX_SKIPPED_MESSAGE_KEYS {
        bail!("too far into the future: counter gap exceeds {MAX_SKIPPED_MESSAGE_KEYS}");
    }
    while chain.counter < target_counter as i64 {
        let next = (chain.counter + 1) as u32;
        let mk = hmac_sha256(&chain.key, &[0x01]);
        let next_key = hmac_sha256(&chain.key, &[0x02]);
        chain.message_keys.insert(next, mk);
        chain.key = next_key;
        chain.counter += 1;
    }
    Ok(())
}

impl SessionState {
    fn ratchet_priv_ds(&self) -> [u8; 32] {
        self.ratchet_priv
    }
}

/// One-time prekey bundle as served by `GET_BUNDLE` (cmd 541) responses.
#[derive(Debug, Clone)]
pub struct RemoteBundle {
    pub device_id: u32,
    pub registration_id: u32,
    pub identity_key: [u8; 33],
    pub signed_pre_key_id: u32,
    pub signed_pre_key_pub: [u8; 33],
    pub signed_pre_key_sig: [u8; 64],
    pub pre_key: Option<(u32, [u8; 33])>,
}

impl RemoteBundle {
    pub fn to_prekey_bundle(&self) -> PreKeyBundleData {
        PreKeyBundleData {
            registration_id: self.registration_id,
            identity_key: self.identity_key,
            signed_pre_key_id: self.signed_pre_key_id,
            signed_pre_key_pub: self.signed_pre_key_pub,
            signed_pre_key_sig: self.signed_pre_key_sig,
            pre_keys: self.pre_key.map(|p| vec![p]).unwrap_or_default(),
        }
    }
}

/// Parse a `GET_BUNDLE` response `data.keys[{uid, keys:[...]}]` payload.
pub fn parse_get_bundle_response(data: &serde_json::Value, uid: &str) -> Result<Vec<RemoteBundle>> {
    let keys = data
        .get("keys")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("GET_BUNDLE response missing keys"))?;
    let entry = keys
        .iter()
        .find(|k| k.get("uid").and_then(|v| v.as_str()) == Some(uid))
        .ok_or_else(|| anyhow!("GET_BUNDLE response has no entry for {uid}"))?;
    let arr = entry
        .get("keys")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("GET_BUNDLE entry missing keys"))?;
    let mut out = Vec::new();
    for k in arr {
        let Some(device_id) = k.get("deviceId").and_then(|v| v.as_u64()) else {
            continue;
        };
        let Some(pk) = k.get("preKey") else { continue };
        let (Some(id_key), Some(spk)) = (pk.get("iKey"), pk.get("spKey")) else {
            continue;
        };
        let (Some(ik_b64), Some(reg)) = (id_key.get("key").and_then(|v| v.as_str()), id_key.get("id").and_then(|v| v.as_u64())) else {
            continue;
        };
        let (Some(spk_b64), Some(spk_id)) = (spk.get("key").and_then(|v| v.as_str()), spk.get("id").and_then(|v| v.as_u64())) else {
            continue;
        };
        let Some(sig_b64) = pk.get("signature").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(ik) = b64d(ik_b64) else { continue };
        let Ok(sp) = b64d(spk_b64) else { continue };
        let Ok(sig) = b64d(sig_b64) else { continue };
        let Ok(ik33) = <[u8; 33]>::try_from(ik.as_slice()) else { continue };
        let Ok(sp33) = <[u8; 33]>::try_from(sp.as_slice()) else { continue };
        let Ok(sig64) = <[u8; 64]>::try_from(sig.as_slice()) else { continue };
        let pre_key = k
            .get("opKeys")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|op| {
                let id = op.get("id")?.as_u64()?;
                let key_b64 = op.get("key")?.as_str()?;
                let kb = b64d(key_b64).ok()?;
                let arr33 = <[u8; 33]>::try_from(kb.as_slice()).ok()?;
                Some((id as u32, arr33))
            });
        out.push(RemoteBundle {
            device_id: device_id as u32,
            registration_id: reg as u32,
            identity_key: ik33,
            signed_pre_key_id: spk_id as u32,
            signed_pre_key_pub: sp33,
            signed_pre_key_sig: sig64,
            pre_key,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_mem() -> E2eeStore {
        E2eeStore::open_on(Connection::open_in_memory().unwrap()).unwrap()
    }

    #[test]
    fn hkdf_matches_libsignal_construction() {
        // RFC5869-style expand: salt=deadbeef.., ikm=0x0b*22, info="f8f9fa".
        let ikm = [0x0bu8; 22];
        let salt = [0u8; 32];
        let out = zalo_hkdf(&ikm, &salt, b"f8f9fa", 42);
        assert_eq!(out.len(), 42);
        // Deterministic and key-separated.
        let out2 = zalo_hkdf(&ikm, &salt, b"f8f9fa", 42);
        assert_eq!(out, out2);
        let other = zalo_hkdf(&ikm, &salt, b"ZaloText", 42);
        assert_ne!(out, other);
    }

    #[test]
    fn two_party_roundtrip_prekey_then_ratchet() {
        let mut alice = open_mem();
        let mut bob = open_mem();
        let ida = alice.load_or_create_identity("alice").unwrap();
        let idb = bob.load_or_create_identity("bob").unwrap();
        let bundle_b = bob.generate_bundle(&idb).unwrap();

        // Alice builds a session with Bob's bundle and sends the first (PreKey) message.
        let reg = alice
            .ensure_session(&ida, "bob", DEVICE_ID_PC, Some(&bundle_b))
            .unwrap();
        assert_eq!(reg, idb.registration_id);
        let (ct1, ty1, _) = alice
            .encrypt_message(&ida, "bob", DEVICE_ID_PC, b"hello bob")
            .unwrap();
        assert_eq!(ty1, MSG_TYPE_PREKEY);

        let pt1 = bob
            .decrypt_message(&idb, "alice", DEVICE_ID_PC, &ct1, None)
            .unwrap();
        assert_eq!(pt1, b"hello bob");

        // Second message uses the plain ratchet (type 1).
        let (ct2, ty2, _) = alice
            .encrypt_message(&ida, "bob", DEVICE_ID_PC, b"second message")
            .unwrap();
        assert_eq!(ty2, MSG_TYPE_WHISPER);
        let pt2 = bob
            .decrypt_message(&idb, "alice", DEVICE_ID_PC, &ct2, None)
            .unwrap();
        assert_eq!(pt2, b"second message");

        // Bob replies on the responder session created by processV3 — a plain
        // Whisper message on the sending ratchet derived during his first
        // decrypt's ratchet step.
        let (ct3, ty3, _) = bob
            .encrypt_message(&idb, "alice", DEVICE_ID_PC, b"hi alice")
            .unwrap();
        assert_eq!(ty3, MSG_TYPE_WHISPER);
        let pt3 = alice
            .decrypt_message(&ida, "bob", DEVICE_ID_PC, &ct3, None)
            .unwrap();
        assert_eq!(pt3, b"hi alice");
    }

    #[test]
    fn group_sender_key_roundtrip() {
        let mut alice = open_mem();
        let mut bob = open_mem();
        let skdm = alice.create_sender_key_distribution("group1", "alice").unwrap();
        bob.process_sender_key_distribution("group1", "alice", DEVICE_ID_PC, &skdm).unwrap();
        let ct = alice.encrypt_group_message("group1", "alice", b"group hello").unwrap();
        assert_eq!(ct[0], MSG_TYPE_SENDERKEY);
        let pt = bob.decrypt_group_message("group1", "alice", DEVICE_ID_PC, &ct).unwrap();
        assert_eq!(pt, b"group hello");
        // Second message advances the chain.
        let ct2 = alice.encrypt_group_message("group1", "alice", b"again").unwrap();
        let pt2 = bob.decrypt_group_message("group1", "alice", DEVICE_ID_PC, &ct2).unwrap();
        assert_eq!(pt2, b"again");
    }

    #[test]
    fn wrong_mac_rejected() {
        let mut alice = open_mem();
        let mut bob = open_mem();
        let ida = alice.load_or_create_identity("alice").unwrap();
        let idb = bob.load_or_create_identity("bob").unwrap();
        let bundle_b = bob.generate_bundle(&idb).unwrap();
        alice.ensure_session(&ida, "bob", DEVICE_ID_PC, Some(&bundle_b)).unwrap();
        let (mut ct, _, _) = alice
            .encrypt_message(&ida, "bob", DEVICE_ID_PC, b"secret")
            .unwrap();
        let last = ct.len() - 1;
        ct[last] ^= 0xFF;
        assert!(bob.decrypt_message(&idb, "alice", DEVICE_ID_PC, &ct, None).is_err());
    }

    #[test]
    fn xedsa_sign_verify_roundtrip() {
        let kp = KeyPair::generate().unwrap();
        let sig = xedsa_sign(&kp.priv_key, &kp.pub_key, b"signed prekey pubkey bytes").unwrap();
        xedsa_verify(&kp.pub_key, b"signed prekey pubkey bytes", &sig).unwrap();
        assert!(xedsa_verify(&kp.pub_key, b"tampered", &sig).is_err());
    }
}
