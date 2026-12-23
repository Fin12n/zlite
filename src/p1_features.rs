//! P1 feature APIs: account privacy settings, GIF search, multi-undo, board CRUD,
//! quick messages, conversation labels, auto-delete, archived chats, and group admin.
//!
//! Protocol evidence is documented in `re-notes/48_p1_abcd_apis.md`.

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

fn require_login(s: &Session) -> Result<()> {
    if s.login.is_none() {
        anyhow::bail!("chưa đăng nhập");
    }
    Ok(())
}


/// Fetch account/privacy settings (`GET auth /api/setting/me`, cmd `12113`).
pub async fn fetch_settings(s: &Session) -> Result<Value> {
    require_login(s)?;
    let url = format!("{}/api/setting/me?{}", s.domains.auth, s.common_params());
    let resp = s.get(&url).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_settings")
}

/// Update account/privacy settings (`GET auth /api/setting/update`, cmd `12033`).
pub async fn update_settings(s: &Session, settings: &Value) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(settings)?;
    let url = format!(
        "{}/api/setting/update?{}&params={enc}",
        s.domains.auth,
        s.common_params()
    );
    let resp = s.get(&url).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_settings")
}

/// Update user online/privacy mode (`GET profile /api/social/profile/mode`, cmd `11865`).
pub async fn update_user_mode(s: &Session, mode: i32) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({ "mode": mode }))?;
    let path = format!("/api/social/profile/mode?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("profile", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_user_mode")
}

/// Update account language (`GET profile /api/social/profile/updatelang`, cmd `11289`).
pub async fn update_account_language(s: &Session, lang: &str) -> Result<Value> {
    require_login(s)?;
    let normalized = if lang.trim().eq_ignore_ascii_case("en") {
        "EN"
    } else {
        "VI"
    };
    let enc = s.encoded_params(&json!({ "language": normalized }))?;
    let path = format!(
        "/api/social/profile/updatelang?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("profile", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_account_language")
}


/// Undo multiple messages in a 1-1 or group thread
/// (`POST /api/message/multi_undo` cmd `12115` / `POST /api/group/multi_undomsg` cmd `12116`).
pub async fn undo_multi_messages(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    msgs: &[Value],
) -> Result<Value> {
    require_login(s)?;
    if msgs.is_empty() {
        anyhow::bail!("msgs must not be empty");
    }
    let (service, endpoint, body) = if is_group {
        let grid = strip_group_prefix(thread_id);
        (
            "group",
            "/api/group/multi_undomsg",
            json!({ "grid": grid, "msgs": msgs }),
        )
    } else {
        (
            "chat",
            "/api/message/multi_undo",
            json!({ "toid": thread_id.trim(), "msgs": msgs }),
        )
    };
    let enc = s.encoded_params(&body)?;
    let path = format!("{endpoint}?{}", s.common_params());
    let resp = s
        .post_endpoint_form(service, &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "undo_multi_messages")
}

/// Fetch trending GIFs (`GET sticker /api/message/giphy/trending`, cmd `11296`).
pub async fn fetch_trending_gifs(s: &Session, offset: u32, limit: u32) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "offset": offset,
        "limit": if limit == 0 { 20 } else { limit },
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/message/giphy/trending?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("sticker", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_trending_gifs")
}

/// Search GIFs by keyword (`GET sticker /api/message/giphy/search`, cmd `11297`).
pub async fn search_gifs(s: &Session, keyword: &str, offset: u32, limit: u32) -> Result<Value> {
    require_login(s)?;
    let kw = keyword.trim();
    if kw.is_empty() {
        return fetch_trending_gifs(s, offset, limit).await;
    }
    let body = json!({
        "keyword": kw,
        "offset": offset,
        "limit": if limit == 0 { 20 } else { limit },
    });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/message/giphy/search?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("sticker", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "search_gifs")
}

/// Remove a group board topic (`POST group_board /api/board/topic/remove`, cmd `12143`).
pub async fn remove_group_board_topic(
    s: &Session,
    group_id: &str,
    topic_id: &str,
) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "topicId": topic_id.trim(),
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/board/topic/remove?{}", s.common_params());
    let resp = s
        .post_endpoint_form("group_board", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "remove_group_board_topic")
}

/// Fetch reminder details on a group board (`GET group_board /api/board/topic/getReminder`, cmd `12088`).
pub async fn fetch_board_reminder(s: &Session, event_id: &str) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "eventId": event_id.trim(),
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/board/topic/getReminder?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("group_board", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_board_reminder")
}

/// Fetch reminder RSVP responders (`GET group_board /api/board/topic/listResponseEvent`, cmd `12086`).
pub async fn fetch_board_reminder_responses(s: &Session, event_id: &str) -> Result<Value> {
    require_login(s)?;
    let body = json!({ "eventId": event_id.trim() });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/board/topic/listResponseEvent?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("group_board", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_board_reminder_responses")
}

/// Answer a group reminder (`POST group_board /api/board/topic/updateEventResponse`, cmd `12087`).
/// `resp_type`: 1 = accept (Tham gia), 2 = reject (Không tham gia) — `EVENT_STATUS` in Zalo PC.
pub async fn respond_board_reminder(
    s: &Session,
    group_id: &str,
    resp_type: i64,
    event_id: &str,
) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "type": resp_type,
        "eventId": event_id.trim(),
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/board/topic/updateEventResponse?{}", s.common_params());
    let resp = s
        .post_endpoint_form("group_board", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "respond_board_reminder")
}

/// Create or update a 1-1 board reminder/note
/// (`POST group_board /api/board/oneone/create` cmd `12429` or `update` cmd `12430`).
pub async fn upsert_oneone_board_item(
    s: &Session,
    object_data: &Value,
    is_update: bool,
) -> Result<Value> {
    require_login(s)?;
    let obj_str = serde_json::to_string(object_data)?;
    let body = if is_update {
        json!({ "objectData": obj_str })
    } else {
        json!({ "objectData": obj_str, "imei": s.imei })
    };
    let enc = s.encoded_params(&body)?;
    let endpoint = if is_update {
        "/api/board/oneone/update"
    } else {
        "/api/board/oneone/create"
    };
    let path = format!("{endpoint}?{}", s.common_params());
    let resp = s
        .post_endpoint_form("group_board", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "upsert_oneone_board_item")
}

/// Remove a 1-1 board reminder/note (`POST group_board /api/board/oneone/remove`, cmd `12431`).
pub async fn remove_oneone_board_item(
    s: &Session,
    uid: &str,
    reminder_id: &str,
) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "uid": uid.trim(),
        "reminderId": reminder_id.trim(),
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/board/oneone/remove?{}", s.common_params());
    let resp = s
        .post_endpoint_form("group_board", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "remove_oneone_board_item")
}


/// Fetch quick message shortcuts (`GET quick_message /api/quickmessage/list`, cmd `12025`).
pub async fn fetch_quick_messages(s: &Session, version: i64) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "version": version,
        "lang": 0,
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/quickmessage/list?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("quick_message", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_quick_messages")
}

/// Create a quick message shortcut (`GET quick_message /api/quickmessage/create`, cmd `12029`).
pub async fn create_quick_message(
    s: &Session,
    keyword: &str,
    message: &str,
) -> Result<Value> {
    require_login(s)?;
    let kw = keyword.trim();
    if kw.is_empty() || message.trim().is_empty() {
        anyhow::bail!("keyword and message must not be empty");
    }
    let body = json!({
        "keyword": kw,
        "message": message,
        "media": Value::Null,
        "type": 0,
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/quickmessage/create?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("quick_message", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "create_quick_message")
}

/// Update a quick message shortcut (`GET quick_message /api/quickmessage/update`, cmd `12026`).
pub async fn update_quick_message(
    s: &Session,
    item_id: i64,
    keyword: &str,
    message: &str,
) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "itemId": item_id,
        "keyword": keyword.trim(),
        "message": message,
        "media": Value::Null,
        "type": 0,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/quickmessage/update?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("quick_message", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_quick_message")
}

/// Delete quick message shortcuts (`GET quick_message /api/quickmessage/delete`, cmd `12032`).
pub async fn delete_quick_messages(s: &Session, item_ids: &[i64]) -> Result<Value> {
    require_login(s)?;
    if item_ids.is_empty() {
        anyhow::bail!("item_ids must not be empty");
    }
    let body = json!({ "itemIds": item_ids });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/quickmessage/delete?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("quick_message", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "delete_quick_messages")
}

/// Fetch conversation labels (`GET label /api/convlabel/get`, cmd `12161`).
pub async fn fetch_conversation_labels(s: &Session) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({ "imei": s.imei }))?;
    let path = format!("/api/convlabel/get?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("label", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_conversation_labels")
}

/// Update conversation labels (`POST label /api/convlabel/update`, cmd `12160`).
pub async fn update_conversation_labels(
    s: &Session,
    label_data: &Value,
    version: i64,
) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "labelData": label_data,
        "version": version,
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/convlabel/update?{}", s.common_params());
    let resp = s
        .post_endpoint_form("label", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_conversation_labels")
}

/// Fetch auto-delete conversation settings (`GET conversation /api/conv/autodelete/getConvers`, cmd `12022`).
pub async fn fetch_autodelete_conversations(s: &Session) -> Result<Value> {
    require_login(s)?;
    let enc = s.encoded_params(&json!({}))?;
    let path = format!(
        "/api/conv/autodelete/getConvers?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("conversation", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_autodelete_conversations")
}

/// Update auto-delete TTL for a conversation (`POST conversation /api/conv/autodelete/updateConvers`, cmd `12023`).
pub async fn update_autodelete_conversation(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    ttl_seconds: i64,
) -> Result<Value> {
    require_login(s)?;
    let tid = if is_group {
        strip_group_prefix(thread_id)
    } else {
        thread_id.trim().to_string()
    };
    let body = json!({
        "threadId": tid,
        "isGroup": is_group,
        "ttl": ttl_seconds.max(0),
        "clientLang": "vi",
    });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/conv/autodelete/updateConvers?{}&params={enc}",
        s.common_params()
    );
    let resp = s
        .post_endpoint_form("conversation", &path, String::new())
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_autodelete_conversation")
}

/// Fetch archived chats (`GET label /api/archivedchat/list`, cmd `12076`).
pub async fn fetch_archived_chats(s: &Session, version: i64) -> Result<Value> {
    require_login(s)?;
    let body = json!({ "version": version, "imei": s.imei });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/archivedchat/list?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("label", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_archived_chats")
}

/// Archive or unarchive chats (`POST label /api/archivedchat/update`, cmd `12077`).
pub async fn update_archived_chats(
    s: &Session,
    ids: &[String],
    version: i64,
    action_type: i32,
) -> Result<Value> {
    require_login(s)?;
    if ids.is_empty() {
        anyhow::bail!("ids must not be empty");
    }
    let body = json!({
        "ids": ids,
        "version": version,
        "actionType": action_type,
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/archivedchat/update?{}", s.common_params());
    let resp = s
        .post_endpoint_form("label", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_archived_chats")
}


/// Add or remove group deputies/admins
/// (`GET group /api/group/admins/add` cmd `11814` / `remove` cmd `11815`).
pub async fn update_group_admins(
    s: &Session,
    group_id: &str,
    members: &[String],
    add: bool,
) -> Result<Value> {
    require_login(s)?;
    let grid = strip_group_prefix(group_id);
    if grid.is_empty() || members.is_empty() {
        anyhow::bail!("group_id and members must not be empty");
    }
    let body = json!({
        "grid": grid,
        "members": members,
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let endpoint = if add {
        "/api/group/admins/add"
    } else {
        "/api/group/admins/remove"
    };
    let path = format!("{endpoint}?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_group_admins")
}

/// Transfer group ownership (`POST group /api/group/change-owner`, cmd `10063`).
pub async fn change_group_owner(
    s: &Session,
    group_id: &str,
    new_admin_id: &str,
) -> Result<Value> {
    require_login(s)?;
    let grid = strip_group_prefix(group_id);
    let uid = new_admin_id.trim();
    if grid.is_empty() || uid.is_empty() {
        anyhow::bail!("group_id and new_admin_id must not be empty");
    }
    let body = json!({
        "grid": grid,
        "newAdminId": uid,
        "imei": s.imei,
        "language": "vi",
    });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/change-owner?{}", s.common_params());
    let resp = s
        .post_endpoint_form("group", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "change_group_owner")
}

/// Disperse (delete) a group (`POST group /api/group/disperse`, cmd `11832`).
pub async fn disperse_group(s: &Session, group_id: &str) -> Result<Value> {
    require_login(s)?;
    let grid = strip_group_prefix(group_id);
    if grid.is_empty() {
        anyhow::bail!("group_id must not be empty");
    }
    let body = json!({ "imei": s.imei, "grid": grid });
    let enc = s.encoded_params(&body)?;
    let path = format!("/api/group/disperse?{}", s.common_params());
    let resp = s
        .post_endpoint_form("group", &path, format!("params={enc}"))
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "disperse_group")
}

/// Fetch pending group join requests (`GET group /api/group/pending-mems/list`, cmd `10064`).
pub async fn fetch_group_pending_members(s: &Session, group_id: &str) -> Result<Value> {
    require_login(s)?;
    let body = json!({ "grid": strip_group_prefix(group_id), "imei": s.imei });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/group/pending-mems/list?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_group_pending_members")
}

/// Approve or reject pending group members (`GET group /api/group/pending-mems/review`, cmd `10065`).
pub async fn review_group_pending_members(
    s: &Session,
    group_id: &str,
    members: &[String],
    approve: bool,
) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "members": members,
        "isApprove": approve,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/group/pending-mems/review?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "review_group_pending_members")
}

/// Fetch blocked members of a group (`GET group /api/group/blockedmems/list`, cmd `11811`).
pub async fn fetch_group_blocked_members(
    s: &Session,
    group_id: &str,
    page: u32,
    count: u32,
) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "page": page.max(1),
        "count": if count == 0 { 50 } else { count },
        "imei": s.imei,
    });
    let enc = s.encoded_params(&body)?;
    let path = format!(
        "/api/group/blockedmems/list?{}&params={enc}",
        s.common_params()
    );
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "fetch_group_blocked_members")
}

/// Block or unblock members in a group
/// (`GET group /api/group/blockedmems/add` cmd `11812` / `remove` cmd `11813`).
pub async fn set_group_blocked_members(
    s: &Session,
    group_id: &str,
    members: &[String],
    block: bool,
) -> Result<Value> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "members": members,
    });
    let enc = s.encoded_params(&body)?;
    let endpoint = if block {
        "/api/group/blockedmems/add"
    } else {
        "/api/group/blockedmems/remove"
    };
    let path = format!("{endpoint}?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "set_group_blocked_members")
}

/// Update group permissions/settings (`GET group /api/group/setting/update`, cmd `11816`).
pub async fn update_group_settings(
    s: &Session,
    group_id: &str,
    settings: &Value,
) -> Result<Value> {
    require_login(s)?;
    let mut obj = settings.as_object().cloned().unwrap_or_default();
    obj.insert("grid".to_string(), Value::String(strip_group_prefix(group_id)));
    obj.insert("imei".to_string(), Value::String(s.imei.clone()));
    let enc = s.encoded_params(&Value::Object(obj))?;
    let path = format!("/api/group/setting/update?{}&params={enc}", s.common_params());
    let resp = s.get_endpoint("group", &path).await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "update_group_settings")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_group_prefix_handles_variants() {
        assert_eq!(strip_group_prefix("g12345"), "12345");
        assert_eq!(strip_group_prefix("group_12345"), "12345");
        assert_eq!(strip_group_prefix("  12345 "), "12345");
    }

    #[test]
    fn reject_nonzero_detects_server_errors() {
        let ok = json!({ "error_code": 0, "data": {} });
        assert!(reject_nonzero(ok, "test").is_ok());
        let err = json!({ "error_code": 275, "error_message": "not admin" });
        assert!(reject_nonzero(err, "test").is_err());
    }
}
