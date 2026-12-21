//! Bank transfer & bank card APIs (`/api/transfer/*` on `zimsg`).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::chat::next_client_message_id;
use crate::session::Session;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankCardPayload {
    pub bin_bank: String,
    pub num_acc_bank: String,
    pub name_acc_bank: String,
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

fn zimsg_url(s: &Session, path_and_query: &str) -> String {
    let candidates = s.domains.candidates("zimsg");
    let host = candidates
        .first()
        .map(String::as_str)
        .unwrap_or("https://zimsg.zaloapp.com");
    format!("{}{}", host.trim_end_matches('/'), path_and_query)
}

/// Fetch supported bank list & BIN configuration (`GET zimsg /api/transfer/conf`, cmd `15309`).
pub async fn fetch_transfer_conf(s: &Session) -> Result<Value> {
    let url = zimsg_url(s, &format!("/api/transfer/conf?{}", s.common_params()));
    let resp = s.get(&url).await.context("fetch_transfer_conf failed")?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "transfer/conf")
}

/// Fetch saved bank accounts (`GET zimsg /api/transfer/list`, cmd `15298`).
pub async fn fetch_bank_cards(s: &Session, page: u32, limit: u32) -> Result<Value> {
    let params_json = json!({
        "page": page,
        "limit": limit.max(1),
    });
    let enc = s.encoded_params(&params_json)?;
    let url = zimsg_url(
        s,
        &format!("/api/transfer/list?{}&params={enc}", s.common_params()),
    );
    let resp = s.get(&url).await.context("fetch_bank_cards failed")?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "transfer/list")
}

/// Create a saved bank account (`POST zimsg /api/transfer/create`, cmd `15306`).
pub async fn create_bank_account(
    s: &Session,
    bin: &str,
    bank_number: &str,
    holder_name: &str,
) -> Result<Value> {
    let payload = json!({
        "bin": bin.trim(),
        "bank_number": bank_number.trim(),
        "holder_name": holder_name.trim(),
        "language": "vi",
    });
    let enc = s.encoded_params(&payload)?;
    let url = zimsg_url(s, &format!("/api/transfer/create?{}", s.common_params()));
    let resp = s
        .post_form(&url, format!("params={enc}"))
        .await
        .context("create_bank_account failed")?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "transfer/create")
}

/// Update an existing saved bank account (`POST zimsg /api/transfer/update`, cmd `15307`).
pub async fn update_bank_account(
    s: &Session,
    account_id: i64,
    bin: &str,
    bank_number: &str,
    holder_name: &str,
) -> Result<Value> {
    let payload = json!({
        "account_id": account_id,
        "bin": bin.trim(),
        "bank_number": bank_number.trim(),
        "holder_name": holder_name.trim(),
        "language": "vi",
    });
    let enc = s.encoded_params(&payload)?;
    let url = zimsg_url(s, &format!("/api/transfer/update?{}", s.common_params()));
    let resp = s
        .post_form(&url, format!("params={enc}"))
        .await
        .context("update_bank_account failed")?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "transfer/update")
}

/// Delete a saved bank account (`POST zimsg /api/transfer/delete`, cmd `15308`).
pub async fn delete_bank_account(s: &Session, account_id: i64) -> Result<Value> {
    let payload = json!({ "account_id": account_id });
    let enc = s.encoded_params(&payload)?;
    let url = zimsg_url(s, &format!("/api/transfer/delete?{}", s.common_params()));
    let resp = s
        .post_form(&url, format!("params={enc}"))
        .await
        .context("delete_bank_account failed")?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "transfer/delete")
}

/// Build the JSON payload for `/api/transfer/card`.
pub fn build_transfer_card_payload(
    dest_uid: &str,
    is_group: bool,
    card: &BankCardPayload,
    cli_msg_id: &str,
    ts_msg: i64,
) -> Value {
    json!({
        "binBank": card.bin_bank.trim(),
        "numAccBank": card.num_acc_bank.trim(),
        "nameAccBank": card.name_acc_bank.trim(),
        "cliMsgId": cli_msg_id,
        "tsMsg": ts_msg,
        "destUid": dest_uid,
        "destType": if is_group { 1 } else { 0 },
    })
}

/// Send a bank transfer card into a 1-1 or group chat (`POST zimsg /api/transfer/card`, cmd `15220`).
pub async fn send_bank_card(
    s: &Session,
    dest_uid: &str,
    is_group: bool,
    card: &BankCardPayload,
) -> Result<Value> {
    let cli_msg_id = next_client_message_id().to_string();
    let ts_msg = (crate::login::unix_now() as i64) * 1000;
    let payload = build_transfer_card_payload(dest_uid, is_group, card, &cli_msg_id, ts_msg);
    let enc = s.encoded_params(&payload)?;
    let url = zimsg_url(s, &format!("/api/transfer/card?{}", s.common_params()));
    let resp = s
        .post_form(&url, format!("params={enc}"))
        .await
        .context("send_bank_card failed")?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "transfer/card")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_transfer_card_payload_sets_dest_type_and_bank_fields() {
        let card = BankCardPayload {
            bin_bank: "970436".to_string(),
            num_acc_bank: "0123456789".to_string(),
            name_acc_bank: "NGUYEN VAN A".to_string(),
        };
        let p_dm = build_transfer_card_payload("10001", false, &card, "c1", 1700000000000);
        assert_eq!(p_dm["destType"], 0);
        assert_eq!(p_dm["binBank"], "970436");
        assert_eq!(p_dm["numAccBank"], "0123456789");

        let p_grp = build_transfer_card_payload("20002", true, &card, "c2", 1700000000000);
        assert_eq!(p_grp["destType"], 1);
        assert_eq!(p_grp["destUid"], "20002");
    }
}
