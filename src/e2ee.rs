//! E2EE (End-to-End Encryption) Signal control & AES-GCM payload helpers + Location sharing.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::chat::{send_link_message, LinkMetadata};
use crate::session::Session;

/// Zalo WebSocket Signal command IDs extracted from Zalo PC 26.11.20 (`SignalCommands`).
pub mod signal_cmd {
    pub const SUBMIT_BUNDLE: u16 = 540;
    pub const GET_BUNDLE: u16 = 541;
    pub const SUBMIT_PREKEYS: u16 = 542;
    pub const INIT_SESSION: u16 = 543;
    pub const ACK_INIT_SESSION: u16 = 544;
    pub const DELETE_KEY: u16 = 547;
    pub const REQUEST_PREKEYS: u16 = 549;
    pub const CHECK_COMPATIBLE: u16 = 560;
    pub const INIT_SESSION_GROUP: u16 = 561;
    pub const CHECK_COMPATIBLE_GROUP: u16 = 562;
    pub const GET_LIST_USER_E2EE: u16 = 563;
    pub const GET_KEY_ID: u16 = 564;
    pub const DISABLE_E2EE: u16 = 580;
    pub const ENABLE_E2EE: u16 = 581;
    pub const DOWNGRADE_E2EE_GROUP: u16 = 582;
}

/// Coordinates and metadata for a shared Location card.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocationPayload {
    pub lat: f64,
    pub lon: f64,
    pub name: String,
    pub address: String,
}

impl LocationPayload {
    pub fn maps_url(&self) -> String {
        format!("https://www.google.com/maps?q={:.6},{:.6}", self.lat, self.lon)
    }

    pub fn display_title(&self) -> String {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            format!("Vị trí ({:.5}, {:.5})", self.lat, self.lon)
        } else {
            trimmed.to_string()
        }
    }

    pub fn display_desc(&self) -> String {
        let addr = self.address.trim();
        if addr.is_empty() {
            format!("Tọa độ: {:.6}, {:.6}", self.lat, self.lon)
        } else {
            format!("{addr} ({:.6}, {:.6})", self.lat, self.lon)
        }
    }
}

fn reject_nonzero(resp: Value, op: &str) -> Result<Value> {
    let code = resp.get("error_code").and_then(Value::as_i64).unwrap_or(0);
    if code != 0 {
        let msg = resp
            .get("error_message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        anyhow::bail!("{op} failed (error_code={code}): {msg}");
    }
    Ok(resp)
}

/// Encrypt an E2EE UTF-8 plaintext with a 256-bit AES-GCM session key and 12-byte random nonce.
/// Output format: `base64(nonce[12] || ciphertext_with_tag)`.
pub fn encrypt_e2ee_payload(key_32: &[u8; 32], plaintext: &str) -> Result<String> {
    let cipher = Aes256Gcm::new_from_slice(key_32)
        .map_err(|e| anyhow!("invalid AES-256-GCM key: {e}"))?;
    let mut iv = [0u8; 12];
    getrandom::fill(&mut iv).map_err(|e| anyhow!("rng failed: {e}"))?;
    let nonce = Nonce::from_slice(&iv);
    let ct = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| anyhow!("E2EE encrypt failed: {e}"))?;
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(&iv);
    out.extend_from_slice(&ct);
    Ok(base64::engine::general_purpose::STANDARD.encode(out))
}

/// Decrypt an E2EE payload produced by [`encrypt_e2ee_payload`].
pub fn decrypt_e2ee_payload(key_32: &[u8; 32], encoded: &str) -> Result<String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .context("invalid base64 E2EE payload")?;
    if raw.len() <= 12 {
        return Err(anyhow!("E2EE payload too short"));
    }
    let (iv, ct) = raw.split_at(12);
    let cipher = Aes256Gcm::new_from_slice(key_32)
        .map_err(|e| anyhow!("invalid AES-256-GCM key: {e}"))?;
    let pt = cipher
        .decrypt(Nonce::from_slice(iv), ct)
        .map_err(|e| anyhow!("E2EE decrypt failed: {e}"))?;
    String::from_utf8(pt).context("E2EE plaintext is not valid UTF-8")
}

/// Fetch the list of E2EE-enabled group IDs (`GET /api/group/getlg/e2ee`, cmd `12146`).
///
/// Zalo PC issues this as a plain GET against the group host with only the
/// common params in the query (no `params` body):
/// `getGroupDomain() + "/api/group/getlg/e2ee"`, `getE2eeGroupList()`.
/// The reply `data` is an array of group ids (numbers or strings).
pub async fn fetch_e2ee_groups(s: &Session) -> Result<Vec<String>> {
    let host = s.domains.candidates("group").into_iter().next().unwrap_or_default();
    if host.is_empty() {
        anyhow::bail!("fetch_e2ee_groups: no group host configured");
    }
    let url = format!("{host}/api/group/getlg/e2ee?{}", s.common_params());
    let resp = s
        .get(&url)
        .await
        .context("fetch_e2ee_groups request failed")?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    let body = reject_nonzero(dec, "getlg/e2ee")?;
    let data = body.get("data").unwrap_or(&body);

    let mut ids = Vec::new();
    let arr_opt = data
        .as_array()
        .or_else(|| data.get("e2eeGroupIds").and_then(|v| v.as_array()))
        .or_else(|| data.pointer("/e2eeGroupIds").and_then(|v| v.as_array()));
    if let Some(arr) = arr_opt {
        for item in arr {
            if let Some(id_str) = item.as_str() {
                if !id_str.is_empty() {
                    ids.push(id_str.to_string());
                }
            } else if let Some(id_num) = item.as_i64() {
                ids.push(id_num.to_string());
            } else if let Some(id_obj) = item.get("id").or_else(|| item.get("grid")) {
                if let Some(id_str) = id_obj.as_str() {
                    ids.push(id_str.to_string());
                } else if let Some(id_num) = id_obj.as_i64() {
                    ids.push(id_num.to_string());
                }
            }
        }
    }
    Ok(ids)
}

/// Submit an E2EE text message envelope (`/api/e2ee/pc/message/sms` or `/api/e2ee/pc/group/sms`).
pub async fn send_e2ee_sms(
    s: &Session,
    to_id: &str,
    is_group: bool,
    encrypted_params: Value,
) -> Result<Value> {
    let (service, base_path) = if is_group {
        ("group_e2e", "/api/e2ee/pc/group/sms")
    } else {
        ("chat_e2e", "/api/e2ee/pc/message/sms")
    };
    let mut payload = encrypted_params;
    if let Some(obj) = payload.as_object_mut() {
        if is_group {
            obj.entry("grid").or_insert_with(|| json!(to_id));
        } else {
            obj.entry("toid").or_insert_with(|| json!(to_id));
        }
    }
    let enc = s.encoded_params(&payload)?;
    let path = format!("{base_path}?{}", s.common_params());
    let body = format!("params={enc}");
    let resp = s
        .post_endpoint_form(service, &path, body)
        .await
        .with_context(|| format!("send_e2ee_sms {base_path} failed"))?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "send_e2ee_sms")
}

/// Share a location card to a 1-1 or group conversation using a Google Maps rich link card.
pub async fn send_location(
    s: &Session,
    to_id: &str,
    is_group: bool,
    loc: &LocationPayload,
) -> Result<String> {
    if !(-90.0..=90.0).contains(&loc.lat) || !(-180.0..=180.0).contains(&loc.lon) {
        return Err(anyhow!(
            "Tọa độ không hợp lệ: lat={}, lon={}",
            loc.lat,
            loc.lon
        ));
    }
    let url = loc.maps_url();
    let title = loc.display_title();
    let desc = loc.display_desc();
    let meta = LinkMetadata {
        url: url.clone(),
        title: title.clone(),
        desc,
        thumb: String::new(),
        src: "Google Maps".to_string(),
    };
    let text = format!("📍 {title}\n{url}");
    let resp = send_link_message(s, to_id, &text, &meta, is_group)
        .await
        .context("send_location via send_link_message failed")?;
    let msg_id = resp
        .get("data")
        .and_then(|d| d.get("msgId"))
        .and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string())))
        .unwrap_or_default();
    Ok(msg_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_payload_formats_maps_url_and_labels() {
        let loc = LocationPayload {
            lat: 10.776889,
            lon: 106.700806,
            name: "Nhà hát Thành phố".to_string(),
            address: "7 Công trường Lam Sơn, Q.1, TP.HCM".to_string(),
        };
        assert_eq!(
            loc.maps_url(),
            "https://www.google.com/maps?q=10.776889,106.700806"
        );
        assert_eq!(loc.display_title(), "Nhà hát Thành phố");
        assert!(loc.display_desc().contains("7 Công trường Lam Sơn"));
    }

    #[test]
    fn e2ee_aes_gcm_roundtrip_succeeds() {
        let key = [42u8; 32];
        let msg = "Xin chào E2EE ctdozlite!";
        let enc = encrypt_e2ee_payload(&key, msg).expect("encrypt");
        let dec = decrypt_e2ee_payload(&key, &enc).expect("decrypt");
        assert_eq!(dec, msg);
    }

    #[test]
    fn e2ee_aes_gcm_rejects_wrong_key() {
        let key1 = [1u8; 32];
        let key2 = [2u8; 32];
        let enc = encrypt_e2ee_payload(&key1, "secret").expect("encrypt");
        assert!(decrypt_e2ee_payload(&key2, &enc).is_err());
    }
}
