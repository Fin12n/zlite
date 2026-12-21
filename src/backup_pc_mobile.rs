//! PC -> Mobile chat history backup (`backuppcmobile` chunked upload + local ZIP archive).

use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::chat::Thread;
use crate::session::Session;

/// Default chunk size (1 MiB) for `/api/backuppc2mb/upload`.
pub const DEFAULT_BACKUP_CHUNK_SIZE: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupChunkMeta {
    pub last: u8,
    pub chunk_id: usize,
    pub total_chunk: usize,
    pub size: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupExportSummary {
    pub bkid: String,
    pub thread_count: usize,
    pub message_count: usize,
    pub archive_bytes: usize,
    pub total_chunks: usize,
    pub sha256_hex: String,
    pub local_zip_path: Option<PathBuf>,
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

/// Package loaded conversations and messages into a compressed `.zip` archive in memory
/// and compute its SHA-256 hex digest.
pub fn build_backup_zip(uin: &str, threads: &[Thread]) -> Result<(Vec<u8>, String, usize)> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut msg_total = 0usize;
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        let manifest = json!({
            "version": 1,
            "uin": uin,
            "exported_at_ms": crate::login::unix_now() * 1000,
            "thread_count": threads.len(),
        });
        zip.start_file("manifest.json", options)?;
        zip.write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())?;

        for t in threads {
            msg_total += t.messages.len();
            let safe_id: String = t
                .id
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
                .collect();
            zip.start_file(format!("threads/{safe_id}.json"), options)?;
            zip.write_all(serde_json::to_string(t)?.as_bytes())?;
        }
        zip.finish()?;
    }
    let bytes = buf.into_inner();
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let sha_hex = format!("{:x}", hasher.finalize());
    Ok((bytes, sha_hex, msg_total))
}

/// Query `/api/message/get_backupmsginfo` (cmd `12096`) on the `file` service.
pub async fn get_backup_msg_info(s: &Session) -> Result<Value> {
    let path = format!("/api/message/get_backupmsginfo?{}", s.common_params());
    let resp = s
        .get_endpoint("file", &path)
        .await
        .context("get_backup_msg_info request failed")?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "get_backupmsginfo")
}

/// Upload one backup chunk to `POST /api/backuppc2mb/upload` (cmd `13538`).
pub async fn upload_backup_chunk(
    s: &Session,
    bkid: &str,
    chunk_id: usize,
    total_chunk: usize,
    total_size: usize,
    chunk_bytes: &[u8],
) -> Result<Value> {
    let meta = BackupChunkMeta {
        last: if chunk_id >= total_chunk { 1 } else { 0 },
        chunk_id,
        total_chunk,
        size: total_size,
    };
    let outer = json!({
        "bkid": bkid,
        "batch_data": serde_json::to_string(&meta)?,
    });
    let param_aes = s.encode_aes_raw(&outer)?;
    let candidates = s.domains.candidates("backuppcmobile");
    let host = candidates
        .first()
        .map(String::as_str)
        .unwrap_or("https://bkpc2mb.zaloapp.com");
    let url = format!("{}/api/backuppc2mb/upload?{}", host.trim_end_matches('/'), s.common_params());
    let resp = s
        .post_multipart_fields(
            &url,
            &[("param", &param_aes)],
            "file_data",
            "backup_chunk",
            "application/octet-stream",
            chunk_bytes,
        )
        .await
        .with_context(|| format!("upload_backup_chunk {chunk_id}/{total_chunk} failed"))?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    reject_nonzero(dec, "backuppc2mb/upload")
}

/// Export a backup ZIP (optionally saving a local copy) and upload all chunks to Zalo's
/// PC->Mobile backup service (`POST /api/backuppc2mb/upload`).
pub async fn run_backup_pc_to_mobile<F>(
    s: &Session,
    uin: &str,
    threads: &[Thread],
    save_local_copy: bool,
    mut on_progress: F,
) -> Result<BackupExportSummary>
where
    F: FnMut(usize, usize),
{
    let (zip_bytes, sha256_hex, message_count) = build_backup_zip(uin, threads)?;
    let total_size = zip_bytes.len();
    let total_chunks = total_size.div_ceil(DEFAULT_BACKUP_CHUNK_SIZE).max(1);
    let bkid = format!(
        "pc2mb_{}_{}",
        uin,
        crate::login::unix_now()
    );

    let local_zip_path = if save_local_copy {
        let dir = crate::account_manager::ensure_media_cache_dir()
            .parent()
            .map(|p| p.join("backups"))
            .unwrap_or_else(|| PathBuf::from("backups"));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("backup_{uin}_{}.zip", crate::login::unix_now()));
        std::fs::write(&path, &zip_bytes)?;
        Some(path)
    } else {
        None
    };

    for (idx, chunk) in zip_bytes.chunks(DEFAULT_BACKUP_CHUNK_SIZE).enumerate() {
        let chunk_id = idx + 1;
        upload_backup_chunk(s, &bkid, chunk_id, total_chunks, total_size, chunk).await?;
        on_progress(chunk_id, total_chunks);
    }

    Ok(BackupExportSummary {
        bkid,
        thread_count: threads.len(),
        message_count,
        archive_bytes: total_size,
        total_chunks,
        sha256_hex,
        local_zip_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::ChatMessage;

    #[test]
    fn build_backup_zip_packages_manifest_and_threads() {
        let mut msg = ChatMessage::default();
        msg.id = "m1".to_string();
        msg.sender = "Tester".to_string();
        msg.text = "Hello backup".to_string();

        let mut thread = Thread::default();
        thread.id = "12345".to_string();
        thread.name = "Demo".to_string();
        thread.messages = vec![msg];

        let (bytes, sha, msg_count) = build_backup_zip("999", &[thread]).expect("zip");
        assert!(!bytes.is_empty());
        assert_eq!(sha.len(), 64);
        assert_eq!(msg_count, 1);

        let reader = std::io::Cursor::new(bytes);
        let mut archive = zip::ZipArchive::new(reader).expect("open zip");
        assert!(archive.by_name("manifest.json").is_ok());
        assert!(archive.by_name("threads/12345.json").is_ok());
    }
}
