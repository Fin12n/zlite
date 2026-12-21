//! E2EE dispatch layer: Signal sessions over the live `zpw_ws` socket.
//!
//! Mirrors Zalo PC's `SignalProtocolManager` + `SendMessageManager`:
//! bundle registration (cmd 540), INIT_SESSION (543) on first contact,
//! per-device encryption broadcast to every device of the recipient,
//! Sender Key distribution for groups (561), and submission through
//! `/api/e2ee/pc/message/sms` (16000) / `/api/e2ee/pc/group/sms` (16100)
//! with `listParams` for 1-1 and a single params object for groups
//! (see `sendMsgE2ee` in the shipped bundle).

use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use crate::e2ee_signal::{
    E2eeStore, LocalIdentity, RemoteBundle, DEVICE_ID_PC,
};
use crate::session::Session;
use crate::socket;

/// Marker error type for E2EE-layer failures, so
/// [`crate::session::SessionStatus::from_error`] never mistakes an E2EE
/// endpoint refusal for an expired login session.
#[derive(Debug)]
pub struct E2eeError(pub String);

impl std::fmt::Display for E2eeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for E2eeError {}

/// Wrap any E2EE dispatch failure so callers classify it as unreachable,
/// never as session expiry.
pub fn wrap<T>(r: Result<T>) -> Result<T> {
    r.map_err(|e| anyhow::Error::new(E2eeError(e.to_string())))
}

/// True when `err` (or any cause in its chain) originated in E2EE dispatch.
pub fn is_e2ee_error(err: &anyhow::Error) -> bool {
    err.downcast_ref::<E2eeError>().is_some()
        || err.chain().any(|c| c.to_string().contains("E2EE "))
}

static STORES: std::sync::OnceLock<Mutex<HashMap<String, E2eeStore>>> =
    std::sync::OnceLock::new();
static DEVICE_CACHE: std::sync::OnceLock<Mutex<HashMap<(String, String), Vec<RemoteBundle>>>> =
    std::sync::OnceLock::new();
static MY_REG: std::sync::OnceLock<Mutex<Option<u32>>> = std::sync::OnceLock::new();

fn stores() -> &'static Mutex<HashMap<String, E2eeStore>> {
    STORES.get_or_init(|| Mutex::new(HashMap::new()))
}
fn device_cache() -> &'static Mutex<HashMap<(String, String), Vec<RemoteBundle>>> {
    DEVICE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn my_uin(s: &Session) -> Result<String> {
    s.login
        .as_ref()
        .map(|l| l.uin.clone())
        .filter(|u| !u.is_empty())
        .ok_or_else(|| anyhow!("chưa đăng nhập"))
}

fn with_store<R>(uin: &str, f: impl FnOnce(&mut E2eeStore) -> Result<R>) -> Result<R> {
    let mut map = stores().lock().map_err(|_| anyhow!("e2ee store lock poisoned"))?;
    if !map.contains_key(uin) {
        let path = crate::store::db_path_for_account(uin);
        map.insert(uin.to_string(), E2eeStore::open(&path)?);
    }
    let st = map.get_mut(uin).expect("store just inserted");
    f(st)
}

/// Load (or create) our Signal identity for this account.
pub fn identity(s: &Session) -> Result<LocalIdentity> {
    let uin = my_uin(s)?;
    with_store(&uin, |st| st.load_or_create_identity(&uin))
}

fn identity_reg(s: &Session) -> u32 {
    let cell = MY_REG.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        if g.is_none() {
            if let Ok(id) = identity(s) {
                *g = Some(id.registration_id);
            }
        }
        return g.unwrap_or(0);
    }
    0
}

/// Register our prekey bundle with the server (cmd 540 `SUBMIT_BUNDLE`),
/// exactly like Zalo PC's `registerNewPreKeyBundle` on initialize.
async fn submit_bundle_inner(s: &Session) -> Result<()> {
    let uin = my_uin(s)?;
    let bundle = with_store(&uin, |st| {
        let id = st.load_or_create_identity(&uin)?;
        st.generate_bundle(&id)
    })?;
    let body = json!({
        "delSS": 0,
        "key": {
            "deviceId": DEVICE_ID_PC,
            "preKey": {
                "iKey": { "id": bundle.registration_id, "key": B64.encode(bundle.identity_key) },
                "signature": B64.encode(bundle.signed_pre_key_sig),
                "spKey": { "id": bundle.signed_pre_key_id, "key": B64.encode(bundle.signed_pre_key_pub) }
            },
            "opKeys": bundle.pre_keys.iter().map(|(id, pk)| json!({ "id": id, "key": B64.encode(pk) })).collect::<Vec<_>>()
        }
    });
    let ack = socket::send_signal_and_wait(socket::signal_cmd_ids::SUBMIT_BUNDLE, body, 15_000).await?;
    if ack.error_code != 0 {
        bail!("SUBMIT_BUNDLE failed ({}): {}", ack.error_code, ack.error_message);
    }
    Ok(())
}

/// Ask the server whether our registered key id still matches (cmd 564);
/// when it does not, (re)submit the bundle. Call once after socket auth.
async fn ensure_bundle_registered_inner(s: &Session) -> Result<()> {
    let uin = my_uin(s)?;
    let local_reg = with_store(&uin, |st| Ok(st.load_or_create_identity(&uin)?.registration_id))?;
    let ack = socket::send_signal_and_wait(
        socket::signal_cmd_ids::GET_KEY_ID,
        json!({ "platformType": DEVICE_ID_PC }),
        15_000,
    )
    .await;
    match ack {
        Ok(a) if a.error_code == 0 => {
            let remote = a.data.pointer("/data/keyId").and_then(|v| v.as_u64());
            if remote == Some(local_reg as u64) {
                return Ok(());
            }
            submit_bundle(s).await
        }
        // err == -1 (no key registered): submit. Any other failure (socket
        // not ready yet) also falls through to a submit attempt.
        _ => submit_bundle(s).await,
    }
}

/// Fetch the prekey bundle(s) for `uid` (cmd 541 `GET_BUNDLE`), all devices.
/// Cached per (account, uid) so repeated sends do not re-hit the socket.
async fn fetch_bundles(s: &Session, uid: &str) -> Result<Vec<RemoteBundle>> {
    let uin = my_uin(s)?;
    {
        let cache = device_cache().lock().map_err(|_| anyhow!("device cache poisoned"))?;
        if let Some(v) = cache.get(&(uin.clone(), uid.to_string())) {
            return Ok(v.clone());
        }
    }
    let body = json!({
        "uids": [{ "uid": uid, "deviceId": -1 }],
        "isReInit": 0,
        "msgInfoNoti": 0,
        "isAutoUpgrade": 0,
    });
    let ack = socket::send_signal_and_wait(socket::signal_cmd_ids::GET_BUNDLE, body, 15_000).await?;
    let bundles = crate::e2ee_signal::parse_get_bundle_response(&ack.data, uid)
        .with_context(|| format!("parse GET_BUNDLE for {uid}"))?;
    if let Ok(mut cache) = device_cache().lock() {
        cache.insert((uin, uid.to_string()), bundles.clone());
    }
    Ok(bundles)
}

struct EncryptedFor {
    device_id: u32,
    /// Base64 of `type || body` (`concatMsgWithType`) per field.
    ciphers: Vec<String>,
    registration_id: u32,
    fresh_session: bool,
}

/// Encrypt `fields` for every device of `uid`.
/// Encrypting the first message on a fresh session yields a PreKey frame;
/// Zalo PC additionally sends INIT_SESSION (543) with an init payload and
/// expects the peer to ACK (544) — we send INIT once per fresh session.
async fn encrypt_for_recipient(
    s: &Session,
    uid: &str,
    fields: &[Vec<u8>],
) -> Result<Vec<EncryptedFor>> {
    let uin = my_uin(s)?;
    let bundles = fetch_bundles(s, uid).await?;
    if bundles.is_empty() {
        bail!("người dùng {uid} không có thiết bị E2EE (không lấy được bundle)");
    }
    let mut out = Vec::new();
    for bundle in &bundles {
        // Detect whether a session already exists so we know to INIT.
        let existed = with_store(&uin, |st| {
            let id = st.load_or_create_identity(&uin)?;
            Ok(st.session_exists(&id, uid, bundle.device_id))
        })?;
        let reg = with_store(&uin, |st| {
            let id = st.load_or_create_identity(&uin)?;
            st.ensure_session(&id, uid, bundle.device_id, Some(&bundle.to_prekey_bundle()))
        })?;
        let mut ciphers = Vec::new();
        for f in fields {
            let (framed, _ty, _r) = with_store(&uin, |st| {
                let id = st.load_or_create_identity(&uin)?;
                st.encrypt_message(&id, uid, bundle.device_id, f)
            })?;
            ciphers.push(B64.encode(framed));
        }
        out.push(EncryptedFor {
            device_id: bundle.device_id,
            ciphers,
            registration_id: reg,
            fresh_session: !existed,
        });
    }
    Ok(out)
}

/// Send INIT_SESSION (543) for a fresh 1-1 session: payload is the init
/// message `{"subDevice":[...]}` encrypted for that device, like
/// `buildSession`'s `initMsg`.
async fn send_init_session(s: &Session, uid: &str, device_id: u32) -> Result<()> {
    let uin = my_uin(s)?;
    let init_plain = br#"{"subDevice":[]}"#;
    let (framed, _ty, _r) = with_store(&uin, |st| {
        let id = st.load_or_create_identity(&uin)?;
        st.encrypt_message(&id, uid, device_id, init_plain)
    })?;
    let body = json!({
        "type": 1,
        "uidTo": uid,
        "data": [{ "deviceId": device_id, "data": B64.encode(framed) }],
    });
    let ack = socket::send_signal_and_wait(socket::signal_cmd_ids::INIT_SESSION, body, 15_000).await?;
    if ack.error_code != 0 {
        bail!("INIT_SESSION failed ({}): {}", ack.error_code, ack.error_message);
    }
    Ok(())
}

fn e2ee_ext(s: &Session, registration_id: u32) -> String {
    json!({
        "version": 0,
        "compat_version": 0,
        "sender_iid": identity_reg(s),
        "iid": registration_id,
    })
    .to_string()
}

/// POST one E2EE params object to the pc endpoint (form `params=<enc>`).
/// HTTP POST (not GET): mirrors `_postSendMsg` and the rest of Zalo's API.
async fn submit_e2ee(s: &Session, is_group: bool, action: &str, params: &Value) -> Result<Value> {
    let (service, path) = if is_group {
        ("group_e2e", format!("/api/e2ee/pc/group/{action}"))
    } else {
        ("chat_e2e", format!("/api/e2ee/pc/message/{action}"))
    };
    let enc = s.encoded_params(params)?;
    let hosts = s.domains.candidates(service);
    let host = hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "https://tt-chat3-wpa.api.zaloapp.com".to_string());
    let url = format!("{host}{path}?{}", s.common_params());
    let resp = s.post_form(&url, format!("params={enc}")).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    let code = dec.get("error_code").and_then(|v| v.as_i64()).unwrap_or(0);
    if code != 0 {
        bail!(
            "E2EE {action} error {code}: {}",
            dec.get("error_message").and_then(|v| v.as_str()).unwrap_or("")
        );
    }
    Ok(dec)
}

/// Encrypt and send a 1-1 message. `fields` = [text, stylesJson] like
/// `sendZText`'s `[t, g]`. One params object per recipient device inside a
/// single `listParams` submission (cmd 16000), as `_postSendMsg` does.
async fn send_e2ee_1to1_inner(
    s: &Session,
    to_id: &str,
    fields: &[Vec<u8>],
    client_id: u64,
) -> Result<Value> {
    let targets = encrypt_for_recipient(s, to_id, fields).await?;
    if targets.is_empty() {
        bail!("không mã hoá được cho thiết bị nào của {to_id}");
    }
    // INIT_SESSION for fresh sessions (before the message itself).
    for t in &targets {
        if t.fresh_session {
            send_init_session(s, to_id, t.device_id).await.ok();
        }
    }
    let mut list_params: Vec<Value> = Vec::new();
    for t in &targets {
        let (text_c, styles_c) = (
            t.ciphers.first().cloned().unwrap_or_default(),
            t.ciphers.get(1).cloned().unwrap_or_default(),
        );
        let mut p = json!({
            "toId": to_id,
            "platform": t.device_id,
            "message": text_c,
            "e2eeExt": e2ee_ext(s, t.registration_id),
        });
        if !styles_c.is_empty() && styles_c != B64.encode([0u8]) {
            p["textProperties"] = json!(styles_c);
        }
        list_params.push(p);
    }
    let body = json!({
        "listParams": serde_json::to_string(&list_params)?,
        "destType": 3,
        "threadId": to_id,
        "clientId": client_id,
    });
    submit_e2ee(s, false, "sms", &body).await
}

/// Encrypt and send a group message via Sender Key (cmd 16100): one params
/// object per field, fanned out by the server to all member devices.
/// Distributes our SKDM to member devices first (INIT_SESSION_GROUP, 561).
async fn send_e2ee_group_inner(
    s: &Session,
    grid: &str,
    fields: &[Vec<u8>],
    client_id: u64,
    member_uids: &[String],
) -> Result<Value> {
    let uin = my_uin(s)?;
    let clean_grid = grid
        .trim_start_matches("group_")
        .trim_start_matches('g')
        .trim_start_matches('G')
        .to_string();

    let skdm = with_store(&uin, |st| st.create_sender_key_distribution(&clean_grid, &uin))?;

    // Distribute SKDM: encrypt it per member device (1-1 session) and send
    // INIT_SESSION_GROUP with that payload.
    let mut seen: HashSet<String> = HashSet::new();
    for member in member_uids {
        if member == &uin || !seen.insert(member.clone()) {
            continue;
        }
        let Ok(bundles) = fetch_bundles(s, member).await else {
            continue;
        };
        for bundle in &bundles {
            let existed = with_store(&uin, |st| {
                let id = st.load_or_create_identity(&uin)?;
                Ok(st.session_exists(&id, member, bundle.device_id))
            })?;
            with_store(&uin, |st| {
                let id = st.load_or_create_identity(&uin)?;
                st.ensure_session(&id, member, bundle.device_id, Some(&bundle.to_prekey_bundle()))
            })?;
            let _ = existed;
            let (framed, _ty, _r) = with_store(&uin, |st| {
                let id = st.load_or_create_identity(&uin)?;
                st.encrypt_message(&id, member, bundle.device_id, &skdm)
            })?;
            let init_data = json!({
                "type": 1,
                "uidTo": member,
                "data": [{ "deviceId": bundle.device_id, "data": B64.encode(framed), "ts": crate::login::unix_now() * 1000 }],
                "tId": clean_grid,
            });
            let _ = socket::send_signal_and_wait(
                socket::signal_cmd_ids::INIT_SESSION_GROUP,
                init_data,
                10_000,
            )
            .await;
        }
    }

    // Encrypt fields with our sender key and submit (first param object
    // carries clientId, per sendMsgE2ee group layout).
    for (i, f) in fields.iter().enumerate() {
        let framed = with_store(&uin, |st| st.encrypt_group_message(&clean_grid, &uin, f))?;
        let mut params = json!({
            "grid": clean_grid,
            "message": B64.encode(framed),
            "imei": s.imei,
            "e2eeExt": e2ee_ext(s, 0),
            "visibility": 0,
        });
        if i == 0 {
            params["clientId"] = json!(client_id);
        }
        submit_e2ee(s, true, "sms", &params).await?;
    }
    Ok(json!({ "error_code": 0, "data": { "clientId": client_id } }))
}

/// Send a 1-1 rich link through the E2EE link endpoint (cmd 16002):
/// fields are the eight `extractTextContent` slots for MSG_LINK_CLIENT
/// `[msg, href, src, title, desc, thumb, type, prmE2EE]` — the last slot is
/// replaced server-side by the per-device cipher of the link params hash.
async fn send_e2ee_link_1to1_inner(
    s: &Session,
    to_id: &str,
    fields: &[Vec<u8>],
    client_id: u64,
) -> Result<Value> {
    let targets = encrypt_for_recipient(s, to_id, fields).await?;
    if targets.is_empty() {
        bail!("không mã hoá được cho thiết bị nào của {to_id}");
    }
    for t in &targets {
        if t.fresh_session {
            send_init_session(s, to_id, t.device_id).await.ok();
        }
    }
    let mut list_params: Vec<Value> = Vec::new();
    for t in &targets {
        let g = |i: usize| t.ciphers.get(i).cloned().unwrap_or_default();
        list_params.push(json!({
            "toId": to_id,
            "platform": t.device_id,
            "msg": g(0),
            "href": g(1),
            "src": g(2),
            "title": g(3),
            "desc": g(4),
            "thumb": g(5),
            "type": 0,
            "prmE2EE": g(7),
            "e2eeExt": e2ee_ext(s, t.registration_id),
        }));
    }
    let body = json!({
        "listParams": serde_json::to_string(&list_params)?,
        "destType": 3,
        "threadId": to_id,
        "clientId": client_id,
    });
    submit_e2ee(s, false, "link", &body).await
}

/// Send a 1-1 quote through the E2EE quote endpoint (cmd 16003).
/// `fields` = [text, qmsgText, attachJson, stylesJson, senderName, fromUidPlain, mentionUids...]
/// mirroring `sendMsgQuote`'s `P` vector.
async fn send_e2ee_quote_1to1_inner(
    s: &Session,
    to_id: &str,
    fields: &[Vec<u8>],
    quoted: &crate::chat::ChatMessage,
    client_id: u64,
) -> Result<Value> {
    let targets = encrypt_for_recipient(s, to_id, fields).await?;
    if targets.is_empty() {
        bail!("không mã hoá được cho thiết bị nào của {to_id}");
    }
    for t in &targets {
        if t.fresh_session {
            send_init_session(s, to_id, t.device_id).await.ok();
        }
    }
    let qmsg_id: u64 = quoted.id.parse().unwrap_or(0);
    let qmsg_cli: u64 = quoted.client_message_id.parse().unwrap_or(qmsg_id);
    let mut list_params: Vec<Value> = Vec::new();
    for t in &targets {
        let g = |i: usize| t.ciphers.get(i).cloned().unwrap_or_default();
        let mut p = json!({
            "toId": to_id,
            "platform": t.device_id,
            "message": g(0),
            "qmsg": g(1),
            "qmsgAttach": g(2),
            "qmsgOwnerDName": String::from_utf8_lossy(&fields[4.min(fields.len().saturating_sub(1))]).to_string(),
            "qmsgOwner": g(5),
            "qmsgId": qmsg_id,
            "qmsgCliId": qmsg_cli,
            "qmsgType": 1,
            "qmsgTs": quoted.ts,
            "e2eeExt": e2ee_ext(s, t.registration_id),
        });
        if t.ciphers.len() > 3 && !g(3).is_empty() {
            p["textProperties"] = json!(g(3));
        }
        list_params.push(p);
    }
    let body = json!({
        "listParams": serde_json::to_string(&list_params)?,
        "destType": 3,
        "threadId": to_id,
        "clientId": client_id,
    });
    submit_e2ee(s, false, "quote", &body).await
}

/// Decrypt one incoming text field. `is_group` routes through Sender Key.
/// For 1-1, fields are decrypted in order with the sender's pairwise session.
pub fn decrypt_incoming(
    s: &Session,
    is_group: bool,
    group_id: &str,
    sender_uid: &str,
    sender_device: u32,
    cipher_fields: &[String],
) -> Result<Vec<String>> {
    let uin = my_uin(s)?;
    let mut out = Vec::new();
    for cf in cipher_fields {
        let framed = B64.decode(cf.trim()).with_context(|| "base64 cipher")?;
        if is_group {
            let pt = with_store(&uin, |st| {
                st.decrypt_group_message(group_id, sender_uid, sender_device, &framed)
            })?;
            out.push(String::from_utf8(pt).unwrap_or_default());
        } else {
            let pt = with_store(&uin, |st| {
                let id = st.load_or_create_identity(&uin)?;
                st.decrypt_message(&id, sender_uid, sender_device, &framed, None)
            })?;
            out.push(String::from_utf8(pt).unwrap_or_default());
        }
    }
    Ok(out)
}

/// Process an incoming SKDM (already decrypted from its 1-1 wrapper) into
/// the sender-key store for `group_id`.
pub fn process_skdm(
    s: &Session,
    group_id: &str,
    sender_uid: &str,
    sender_device: u32,
    framed_b64: &str,
) -> Result<()> {
    let uin = my_uin(s)?;
    let framed = B64.decode(framed_b64.trim()).with_context(|| "base64 skdm")?;
    with_store(&uin, |st| st.process_sender_key_distribution(group_id, sender_uid, sender_device, &framed))
}

/// Decrypt an INIT_SESSION_GROUP payload addressed to us: the `data` field
/// of each entry is a 1-1-encrypted SKDM; decrypt and store it.
pub fn process_init_group_payload(
    s: &Session,
    group_id: &str,
    sender_uid: &str,
    sender_device: u32,
    cipher_b64: &str,
) -> Result<()> {
    let uin = my_uin(s)?;
    let framed = B64.decode(cipher_b64.trim()).with_context(|| "base64 init-group cipher")?;
    let skdm = with_store(&uin, |st| {
        let id = st.load_or_create_identity(&uin)?;
        st.decrypt_message(&id, sender_uid, sender_device, &framed, None)
    })?;
    with_store(&uin, |st| {
        st.process_sender_key_distribution(group_id, sender_uid, sender_device, &skdm)
    })
}

/// Public entry point: every failure is tagged [E2eeError] so it can
/// never be classified as session expiry by callers.
pub async fn send_e2ee_1to1(s: &Session, to_id: &str, fields: &[Vec<u8>], client_id: u64) -> Result<Value> {
    wrap(send_e2ee_1to1_inner(s, to_id, fields, client_id).await)
}
pub async fn send_e2ee_group(s: &Session, grid: &str, fields: &[Vec<u8>], client_id: u64, member_uids: &[String]) -> Result<Value> {
    wrap(send_e2ee_group_inner(s, grid, fields, client_id, member_uids).await)
}
pub async fn send_e2ee_link_1to1(s: &Session, to_id: &str, fields: &[Vec<u8>], client_id: u64) -> Result<Value> {
    wrap(send_e2ee_link_1to1_inner(s, to_id, fields, client_id).await)
}
pub async fn send_e2ee_quote_1to1(s: &Session, to_id: &str, fields: &[Vec<u8>], quoted: &crate::chat::ChatMessage, client_id: u64) -> Result<Value> {
    wrap(send_e2ee_quote_1to1_inner(s, to_id, fields, quoted, client_id).await)
}
pub async fn submit_bundle(s: &Session) -> Result<()> {
    wrap(submit_bundle_inner(s).await)
}
pub async fn ensure_bundle_registered(s: &Session) -> Result<()> {
    wrap(ensure_bundle_registered_inner(s).await)
}
