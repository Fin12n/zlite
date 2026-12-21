//! P2 & P3 feature APIs: linked devices, internal AI translate/voice2text,
//! important messages, message effects, group invitation box & community,
//! extended friend lists, LAN discovery, and Zalo Business catalog/autoreply/OA.
//!
//! Protocol evidence is documented in `re-notes/49_p2_p3_apis.md`.

use anyhow::Result;
use serde_json::{json, Value};

use crate::session::Session;

fn strip_group_prefix(id: &str) -> String {
    id.trim()
        .trim_start_matches("group_")
        .trim_start_matches('g')
        .trim_start_matches('G')
        .to_string()
}

fn require_login(s: &Session) -> Result<()> {
    if s.login.is_none() {
        anyhow::bail!("chưa đăng nhập");
    }
    Ok(())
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

// ============================================================================
// P2 — Linked Devices, AI Features, Important Messages, Effects
// ============================================================================

/// Fetch linked devices (`GET authen_extra /api/devices/linked`, cmd `15302`).
pub async fn fetch_linked_devices(s: &Session) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({ "imei": s.imei }))?;
    let path = format!("/api/devices/linked?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("authen_extra", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_linked_devices")
}

/// Request Zalo internal manual translation (`POST chat /api/aifeatures/translate/v1/manual`, cmd `13397`).
pub async fn ai_translate_manual(
    s: &Session,
    text: &str,
    target_lang: &str,
    source_lang: &str,
) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "text": text,
        "target_lang": target_lang,
        "source_lang": source_lang,
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/aifeatures/translate/v1/manual?{}", s.common_params());
    let resp = s
        .post_endpoint_form("chat", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "ai_translate_manual")
}

/// Request Zalo internal voice-to-text (`POST chat /api/aifeatures/voice2text`, cmd `13394`).
pub async fn ai_voice_to_text(s: &Session, payload: &Value) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(payload)?;
    let path = format!("/api/aifeatures/voice2text?{}", s.common_params());
    let resp = s
        .post_endpoint_form("chat", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "ai_voice_to_text")
}

/// Fetch important/starred messages in a conversation (`GET chat /api/message/fetchImportant`, cmd `12114`).
pub async fn fetch_important_messages(
    s: &Session,
    uid: &str,
    newest_id: Option<&str>,
    last_id: Option<&str>,
    limit: u32,
) -> Result<Value> {
    require_login(s)?;
    let mut obj = serde_json::Map::new();
    obj.insert("uid".to_string(), Value::String(uid.trim().to_string()));
    obj.insert(
        "limit".to_string(),
        Value::Number(serde_json::Number::from(if limit == 0 { 50 } else { limit })),
    );
    if let Some(nid) = newest_id.map(str::trim).filter(|v| !v.is_empty()) {
        obj.insert("newestId".to_string(), Value::String(nid.to_string()));
    } else if let Some(lid) = last_id.map(str::trim).filter(|v| !v.is_empty()) {
        obj.insert("lastId".to_string(), Value::String(lid.to_string()));
    }
    let enc = s.encoded_params(&Value::Object(obj))?;
    let path = format!("/api/message/fetchImportant?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("chat", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_important_messages")
}

/// Fetch message effect metadata (`GET sticker /api/message/effects`, cmd `11742`).
pub async fn fetch_message_effects(s: &Session, effect_ids: &[i64]) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({ "effect_ids": effect_ids }))?;
    let path = format!("/api/message/effects?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("sticker", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_message_effects")
}

// ============================================================================
// P2 — Group Invitation Box & Community
// ============================================================================

/// List pending group invitations (`GET group /api/group/inv-box/list`, cmd `12170`).
pub async fn fetch_group_inv_box(s: &Session, page: u32, per_page: u32) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "mpage": 1,
        "page": page,
        "invPerPage": if per_page == 0 { 10 } else { per_page },
        "mcount": 10,
        "lastGroupId": Value::Null,
        "avatar_size": 120,
        "member_avatar_size": 120,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/inv-box/list?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_group_inv_box")
}

/// Join a group from the invitation box (`GET group /api/group/inv-box/join`, cmd `12172`).
pub async fn join_group_from_inv_box(s: &Session, group_id: &str) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "lang": "vi",
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/inv-box/join?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "join_group_from_inv_box")
}

/// Upgrade a group to a community (`GET group /api/group/upgrade/community`, cmd `12180`).
pub async fn upgrade_group_to_community(s: &Session, group_id: &str) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "grId": strip_group_prefix(group_id),
        "language": "vi",
    });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/group/upgrade/community?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "upgrade_group_to_community")
}

// ============================================================================
// P2 — Friends+ (Requested, Recommends, Close Friends) & LAN
// ============================================================================

/// Fetch sent friend requests (`GET friend /api/friend/requested/list`, cmd `12203`).
pub async fn fetch_requested_friends(s: &Session) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({ "imei": s.imei }))?;
    let path = format!("/api/friend/requested/list?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("friend", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_requested_friends")
}

/// Fetch recommended friends (`GET friend /api/friend/recommendsv2/list`, cmd `11437`).
pub async fn fetch_recommended_friends(s: &Session) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({ "imei": s.imei }))?;
    let path = format!(
        "/api/friend/recommendsv2/list?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("friend", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_recommended_friends")
}

/// Fetch close friends list (`GET profile /api/social/friend/getclosedfriends`, cmd `11141`).
pub async fn fetch_close_friends(s: &Session) -> Result<Value> {
    require_login(s)?;
    let path = format!(
        "/api/social/friend/getclosedfriends?{}",
        s.common_params()
    );
    let resp = s.get_endpoint("profile", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_close_friends")
}

/// Add or remove close friends (`POST friend /api/friend/closefr/update`, cmd `11421`).
pub async fn update_close_friend(s: &Session, uid: &str, action: i32) -> Result<Value> {
    require_login(s)?;
    let body = json!({ "fids": [uid.trim()], "action": action });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/friend/closefr/update?{}", s.common_params());
    let resp = s
        .post_endpoint_form("friend", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_close_friend")
}

/// Fetch LAN discovery status (`GET friend_lan /api/lan/status`, cmd `12264`).
pub async fn fetch_lan_status(s: &Session) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({ "imei": s.imei }))?;
    let path = format!("/api/lan/status?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("friend_lan", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_lan_status")
}

/// Fetch friends on the same LAN (`GET friend_lan /api/lan/friends`, cmd `12260`).
pub async fn fetch_lan_friends(s: &Session) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({ "avatar_size": 120 }))?;
    let path = format!("/api/lan/friends?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("friend_lan", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_lan_friends")
}

// ============================================================================
// P3 — Zalo Business / OA (Catalog, Products, AutoReply, OA Block)
// ============================================================================

/// Fetch business catalogs (`POST catalog /api/prodcatalog/catalog/list`, cmd `12038`).
pub async fn fetch_catalogs(s: &Session, params: &Value) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(params)?;
    let path = format!("/api/prodcatalog/catalog/list?{}", s.common_params());
    let resp = s
        .post_endpoint_form("catalog", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_catalogs")
}

/// Fetch products in a catalog (`POST catalog /api/prodcatalog/product/list`, cmd `12039`).
pub async fn fetch_catalog_products(s: &Session, params: &Value) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(params)?;
    let path = format!("/api/prodcatalog/product/list?{}", s.common_params());
    let resp = s
        .post_endpoint_form("catalog", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_catalog_products")
}

/// Fetch business auto-reply rules (`GET auto_reply /api/autoreply/list`, cmd `12048`).
pub async fn fetch_business_autoreplies(s: &Session) -> Result<Value> {
    require_login(s)?;
    let body = json!({ "version": 0, "cliLang": "vi" });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/autoreply/list?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("auto_reply", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_business_autoreplies")
}

/// Block or unblock an Official Account (`POST profile /api/social/oa/block` `12681` / `unblock` `12682`).
pub async fn set_block_oa(s: &Session, oa_id: &str, block: bool) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({ "oaid": oa_id.trim() }))?;
    let endpoint = if block {
        "/api/social/oa/block"
    } else {
        "/api/social/oa/unblock"
    };
    let path = format!("{endpoint}?{}", s.common_params());
    let resp = s
        .post_endpoint_form("profile", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "set_block_oa")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_group_prefix_normalizes_ids() {
        assert_eq!(strip_group_prefix("g8899"), "8899");
        assert_eq!(strip_group_prefix("group_8899"), "8899");
    }

    #[test]
    fn reject_nonzero_reports_error_code() {
        assert!(reject_nonzero(json!({ "error_code": 0 }), "ok").is_ok());
        assert!(reject_nonzero(json!({ "error_code": -1 }), "fail").is_err());
    }
}
