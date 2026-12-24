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
    } else {
        obj.insert("lastId".to_string(), Value::String("-1".to_string()));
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

/// Delete group invitations (`GET group /api/group/inv-box/mdel-inv`, cmd `12171`):
/// `{invitations: JSON([...]), block}`.
pub async fn delete_group_invitations(s: &Session, invitations: &[String], block: bool) -> Result<Value> {
    require_login(s)?;
    let clean: Vec<String> = invitations
        .iter()
        .map(|g| strip_group_prefix(g))
        .filter(|g| !g.is_empty())
        .collect();
    let body = json!({
        "invitations": serde_json::to_string(&clean)?,
        "block": if block { 1 } else { 0 },
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/inv-box/mdel-inv?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "delete_group_invitations")
}

/// Group invitation details (`GET group /api/group/inv-box/inv-info`, cmd `12173`):
/// `{grId, mcount, mpage:1}`.
pub async fn fetch_group_invitation_info(s: &Session, group_id: &str, mcount: u32) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "grId": strip_group_prefix(group_id),
        "mcount": if mcount == 0 { 10 } else { mcount },
        "mpage": 1,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/inv-box/inv-info?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_group_invitation_info")
}

/// Community quota for a group (`GET group /api/group/quota/community`, cmd `12181`):
/// `{language, grId?}`.
pub async fn fetch_quota_community(s: &Session, group_id: Option<&str>) -> Result<Value> {
    require_login(s)?;
    let gr_id = group_id
        .map(|g| json!(strip_group_prefix(g)))
        .unwrap_or(Value::Null);
    let body = json!({ "language": "vi", "grId": gr_id });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/quota/community?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_quota_community")
}

/// Check a member's community quota (`GET group /api/group/quota/members-comm`, cmd `12182`):
/// `{language, grId, uid}`.
pub async fn check_quota_community_member(s: &Session, group_id: &str, uid: &str) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "language": "vi",
        "grId": strip_group_prefix(group_id),
        "uid": uid.trim(),
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/quota/members-comm?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "check_quota_community_member")
}

/// Invite a member to multiple groups (`GET group /api/group/invite/multi`, cmd `12605`):
/// `{grids, member, memberType, srcInteraction, clientLang}`.
pub async fn invite_member_multi(
    s: &Session,
    grids: &[String],
    member: &str,
    member_type: i64,
    src_interaction: i64,
) -> Result<Value> {
    require_login(s)?;
    let clean: Vec<String> = grids.iter().map(|g| strip_group_prefix(g)).collect();
    let body = json!({
        "grids": clean,
        "member": member.trim(),
        "memberType": member_type,
        "srcInteraction": src_interaction,
        "clientLang": "vi",
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/invite/multi?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "invite_member_multi")
}

/// Kick a member from multiple groups (`GET group /api/group/kickout/multi`, cmd `12606`):
/// `{grids, member, srcInteraction}`.
pub async fn kickout_member_multi(
    s: &Session,
    grids: &[String],
    member: &str,
    src_interaction: i64,
) -> Result<Value> {
    require_login(s)?;
    let clean: Vec<String> = grids.iter().map(|g| strip_group_prefix(g)).collect();
    let body = json!({
        "grids": clean,
        "member": member.trim(),
        "srcInteraction": src_interaction,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/kickout/multi?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "kickout_member_multi")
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

/// Remove a recommended friend v1 (`POST friend /api/friend/recommends/remove`, cmd `11432`):
/// `{uid, src}`.
pub async fn remove_recommended_friend(s: &Session, uid: &str, src: i64) -> Result<Value> {
    require_login(s)?;
    let body = json!({ "uid": uid.trim(), "src": src });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/friend/recommends/remove?{}", s.common_params());
    let resp = s.post_endpoint_form("friend", &path, format!("params={enc}")).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "remove_recommended_friend")
}

/// Remove a recommended friend v2 (`POST friend /api/friend/recommendsv2/remove`, cmd `11438`):
/// `{uid, src, type}`.
pub async fn remove_recommended_friend_v2(s: &Session, uid: &str, src: i64, typ: i64) -> Result<Value> {
    require_login(s)?;
    let body = json!({ "uid": uid.trim(), "src": src, "type": typ });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/friend/recommendsv2/remove?{}", s.common_params());
    let resp = s.post_endpoint_form("friend", &path, format!("params={enc}")).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "remove_recommended_friend_v2")
}

/// Fetch phonebook (`GET profile /api/social/friend/phonebook`, cmd `11862`):
/// `lastTimeReq` query (+ optional `src`).
pub async fn fetch_phonebook(s: &Session, last_time_req: i64, src: Option<i64>) -> Result<Value> {
    require_login(s)?;
    let mut path = format!(
        "/api/social/friend/phonebook?{}&lastTimeReq={last_time_req}",
        s.common_params()
    );
    if let Some(src_v) = src {
        if src_v > 0 {
            path.push_str(&format!("&src={src_v}"));
        }
    }
    let resp = s.get_endpoint("profile", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_phonebook")
}

/// Fetch phonebook v2 (`POST profile /api/social/friend/phonebook/v2`, cmd `12428`):
/// `{phonebook_version}` (+ optional `src`).
pub async fn fetch_phonebook_v2(s: &Session, phonebook_version: i64, src: Option<i64>) -> Result<Value> {
    require_login(s)?;
    let body = json!({ "phonebook_version": phonebook_version });
    let enc = s.encoded_params(&body)?;
    let mut path = format!("/api/social/friend/phonebook/v2?{}", s.common_params());
    if let Some(src_v) = src {
        if src_v > 0 {
            path.push_str(&format!("&src={src_v}"));
        }
    }
    let resp = s.post_endpoint_form("profile", &path, format!("params={enc}")).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_phonebook_v2")
}

/// Verify friend list versions (`POST profile /api/social/friend/verify`, cmd `11138`):
/// `{phonebook_version, friend_pversion_map:[uid_ver], avatar_size, language, imei}`.
pub async fn verify_friend_list(s: &Session, friend_pversion_map: &[String], phonebook_version: i64) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "phonebook_version": phonebook_version,
        "friend_pversion_map": friend_pversion_map,
        "avatar_size": 160,
        "language": "vi",
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/social/friend/verify?{}", s.common_params());
    let resp = s.post_endpoint_form("profile", &path, format!("params={enc}")).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "verify_friend_list")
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


/// Fetch business catalogs (`POST catalog /api/prodcatalog/catalog/list`, cmd `12038`).
pub async fn fetch_catalogs(s: &Session, params: &Value) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(params)?;
    let path = format!("/api/prodcatalog/catalog/list?{}", s.common_params());
    let resp = s
        .post_endpoint_form("catalog", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    // Live probe: correct params still yield 113 (not permitted / Business off)
    // for this session flavour; surface it as an empty catalog, not an error.
    if dec.get("error_code").and_then(Value::as_i64) == Some(113) {
        return Ok(json!({ "items": [], "version": 0 }));
    }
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
