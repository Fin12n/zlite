# Báo cáo Phase 1 — Chuẩn hóa Payload, Metadata & Lưu trữ Video

- **Tên nhiệm vụ:** Phase 1: Chuẩn hóa Payload, Metadata & Lưu trữ Video (Video Preview / Inline Player / Unified MediaViewer chuẩn Zalo PC)
- **Thời gian thực hiện:** 06:45:54 — Thứ Hai — 28/12/2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity IDE)
- **Kiểm chứng:** `cargo check --locked` — thành công (exit 0); `scripts/check_invariants.py` đạt R1/R2/R6 (fail duy nhất R11 từ thư mục `re-notes/` local có từ trước, không liên quan thay đổi này)
- **Tuân thủ:** chỉ sửa `src/`; không thêm file trong `tests/`; không thêm `#[cfg(test)]`; không dùng `.unwrap()`/`.expect()`; không thêm dòng comment mới.

## Tóm tắt thay đổi theo file/hàm

### `src/chat.rs`

1. **`ChatMessage` struct** — thêm 2 field mới ngay sau `media_size`, cùng pattern serde:
   - `video_duration_ms: Option<u64>` — `#[serde(default, skip_serializing_if = "Option::is_none")]`
   - `video_file_size: Option<u64>` — `#[serde(default, skip_serializing_if = "Option::is_none")]`
2. **`merge_from`** (gần `media_size`, ~dòng 1061) — thêm `gained_video_duration_ms` / `gained_video_file_size` theo đúng pattern `gained_media_size` (`allows_media && self…is_none() && incoming…is_some()`), gán khi thỏa và đưa vào biểu thức "đã thay đổi" ở cuối hàm.
3. **Vanish clear** (~dòng 1616, cạnh `msg.media_size = None`) — clear thêm `video_duration_ms` / `video_file_size` khi tin hết hạn.
4. **Upsert merge** (~dòng 2731, cạnh `existing_msg.media_size`) — bổ sung hai nhánh điền-khi-rỗng cho `video_duration_ms` / `video_file_size`, giống hệt `media_size`.
5. **`normalize_msg_type`** (~dòng 11255) — `Some(18) | Some(44) => "chat.video"`.
6. **`is_video_msg`** (~dòng 12779) — bổ sung `"44"` và `"chat.video.live.msg"` vào nhóm match video. Các match tương đương khác trong file cũng được bổ sung: nhãn mặc định `"[Video]"` (~dòng 13009) và nguồn lịch sử `Some(18) | Some(44) => Some("Video Zalo")` (~dòng 1413). (Các điểm `18 | 44 => "chat.video"` ở ~7571/7667 và `chat.video.live.msg` ở ~7717/7981 đã có sẵn từ trước.)
7. **Helper mới** (đặt ngay sau `video_size_from_content` / `params_size`):
   - `numeric_u64_value(&Value) -> Option<u64>` (private): chấp nhận số nguyên, số thực (làm tròn), chuỗi số nguyên và chuỗi số thực; trả `None` cho giá trị không hợp lệ hoặc `<= 0` sau làm tròn.
   - `video_duration_ms_from_content(content: &Value) -> Option<u64>` (public): đọc `duration` từ `content.params` trước, sau đó tới `duration` ở top-level; content hỗ trợ cả object lẫn JSON string (tái dùng `content_params` + parse top-level). Trả `None` nếu giá trị là 0/không hợp lệ.
   - `video_file_size_from_content(content: &Value) -> Option<u64>` (public): đọc `fileSize`/`fSize` từ `content.params` trước, sau đó top-level; cùng quy tắc `None` khi 0/không hợp lệ.
   - `format_video_duration_ms(duration_ms: u64) -> Option<String>` (public): `0` → `None`; làm tròn giây theo `Math.round(ms / 1000.0)` như Zalo PC; dưới 1 giờ → `MM:SS` (vd `00:05`, `01:05`), từ 1 giờ → `H:MM:SS` (vd `1:01:05`).
8. **`extract_link_info`** (~dòng 11610) — phát hiện sớm payload video trước khi chọn URL: `videoUrl`/`video_width`/`video_height` ở top-level hoặc trong `params`, hoặc có `oriUrl` kèm `duration`/`thumbUrl` (top-level hoặc trong `params`). Nếu là video, URL được ưu tiên theo thứ tự `["oriUrl", "videoUrl", "playUrl", "href", "normalUrl", "hdUrl", "url", "thumb", "hd"]` (chuẩn Zalo PC `18 === msgType ? oriUrl : href`); nếu không phải video giữ nguyên thứ tự cũ (`href` trước) để không ảnh hưởng ảnh/file/link/thoại.
9. **Construction của `ChatMessage`** (cạnh `media_size` khi parse wire) — khi `is_video_msg`, gán `video_duration_ms` / `video_file_size` từ `raw_content_val` qua hai helper mới; ngược lại `None`.

### `src/store.rs`

1. **Meta carry-over khi upsert JSON** (~dòng 548): thêm `"video_duration_ms"`, `"video_file_size"` vào danh sách key được giữ từ object cũ khi object mới thiếu (cạnh `media_size`).
2. **Load từ SQLite**: thêm biến local `video_duration_ms` / `video_file_size` cạnh `media_size` (~dòng 4445); nhánh tombstone hết hạn clear thêm hai trường này (~dòng 4493); parse từ JSON `meta` bằng `as_u64()` (~dòng 4608); truyền vào struct literal `ChatMessage` (~dòng 4807).
3. **Merge khi hydrate trùng tin** (~dòng 4971): điền-khi-rỗng cho hai trường mới, giống `media_size`.
4. **Ghi meta xuống SQLite** (~dòng 5241): insert `video_duration_ms` / `video_file_size` vào JSON `meta` khi `Some`, theo đúng pattern của `media_size`.

### `src/sync_proto.rs`

- Nhánh video `19 | 25` (~dòng 2347): sau khi ghi `media_size` từ `video_size_from_content`, ghi thêm `video_duration_ms` và `video_file_size` vào `raw_meta` bằng hai helper mới áp trên `normalized.content` (chỉ khi helper trả `Some`).

## Ghi chú

- Không thay đổi hành vi phân loại ảnh/file/link/thoại: nhánh URL cũ được giữ nguyên cho payload không phải video.
- Hai helper parse hỗ trợ đồng thời `content` dạng object và JSON string, `params` dạng object hoặc chuỗi JSON (dùng lại `content_params` sẵn có).
- Chưa chạy `cargo test` theo phân công (toàn bộ test do Lead phụ trách); đã xác nhận bằng `cargo check --locked` và bộ invariants R1/R2/R6.
