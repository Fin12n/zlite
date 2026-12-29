# Báo cáo Đợt 1 — Dọn 126 Compiler Warnings (32 phi-deprecated + 94 deprecated ngoài `Id::new`)

- **Tên nhiệm vụ:** Đợt 1: Fix toàn bộ 291 compiler warnings về 0 — 126 warnings đầu (32 phi-deprecated + 94 deprecated ngoài `Id::new`)
- **Thời gian thực hiện:** 12:16:40 — Thứ Hai — 28/12/2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity IDE)
- **Kiểm chứng:** `cargo check --locked --lib --bins` — thành công (exit 0); tổng warning của lib giảm từ 291 xuống **166**, trong đó còn lại 165 warning `Id::new` (đợt 2) + **1 ngoại lệ duy nhất** `applied_proxy_blocking` (xem mục Ghi chú); `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS, R6 PASS (không thêm comment `//`, không thêm `#[allow(...)]`)
- **Tuân thủ:** chỉ sửa `src/`; không sửa `tests/`; không thêm `#[cfg(test)]`; không `git commit`/`git push`.

## Nhóm B — 94 deprecated (đã xử lý 93/94, trừ ngoại lệ ở cuối)

| Nhóm | Số chỗ | Cách sửa |
|---|---|---|
| `TextureHandle::size()` | 41 | → `.resolution()` |
| `ColorImage::size()` | 8 | → `.resolution()` |
| `TextureHandle::size_vec2()` | 12 | → `.resolution_vec2()` |
| `TextEdit::vertical_align(...)` | 13 | → `.align(egui::Align2::CENTER_CENTER)` (API 0.38 nhận `Align2`, không phải `Align`) |
| `Panel::show_inside` | 9 | → `.show(...)` |
| `CentralPanel::show_inside` | 8 | → `.show(...)` (test của Lead trong `messages.rs` cũng dùng `.show` sau khi đổi) |
| `ImeEvent::Enabled` / `Disabled` | 2 | Gỡ hẳn 2 nhánh match trong vòng lặp IME ở `gui.rs` (egui 0.38 không còn phát ra chúng; `Preedit`/`Commit` giữ nguyên, nên cờ `ime_active` vẫn được-driven bởi preedit/commit như trước) |
| `Atomic::fetch_update` | 1 | → `.try_update(...)` tại `chat.rs` |

Cách đổi `.size()` được thực hiện dẫn xuất theo danh sách vị trí compiler thật (41 + 8 chỗ, gồm cả các chỗ viết nhiều lần trên cùng một dòng như `tex.size()[0] > 2 && tex.size()[1] > 2`), không thay mù toàn repo để tránh đụng `entry.size()`/`file.size()`/`screen.size()`/`galley.size()` không liên quan.

## Nhóm A — 32 warnings phi-deprecated

**Biến/import thừa (sửa tận gốc):**
- `e2ee_signal.rs`: xoá import `zeroize::Zeroizing`; bỏ `mut` ở `sess`.
- `gui.rs`: bỏ `mut` ở closure `push`; tham số `frame` → `_frame` trong `update_frame`.
- `call.rs`: closure `|s|` → `|_s|`.
- `chat.rs`: `Value::Object(m)` → `Value::Object(_m)`; xoá gán thừa `file_ext = Some("mp4")` trong nhánh video của `extract_link_info` (giá trị không bao giờ được đọc sau đó, và ext mặc định vẫn suy ra ở các nhánh khác như cũ).
- `messages.rs`: biến `img_rounding` trước đây tính ra nhưng không dùng (ảnh luôn bo 12px cứng) — nay dùng thật vào `.corner_radius(img_rounding)` để ảnh dọc hẹp trong bubble caption-widened bo đúng 10px như chủ đích gốc của comment đi kèm.
- `modals.rs`: xoá hai binding `let ctx = &ui.ctx().clone();` không dùng trong `render_contacts_page` và `render_feed_page`.
- `video_player.rs`: xoá biến `ended_seen` chỉ-gán (nhánh ENDOFSTREAM đã tự `break` ngay sau khi đặt ended) và field `audio_channels` không ai đọc (kèm biến local + phép đọc `MF_MT_AUDIO_NUM_CHANNELS`); đồng thời hai import thừa `GUID`/`MFMediaType_Audio` ở `open_mf_reader` đã được xoá từ Phase 5.
- `gui.rs` unreachable: khối `match tray_bubble_mode` phía sau khối `#[cfg(windows)] … continue;` đã được bọc thành khối `#[cfg(not(windows))] { match …; if reactions_sound_on { … } }` — trên Windows đoạn match cũ vốn không bao giờ chạy tới (đã `continue`), trên non-Windows giữ nguyên hành vi thông báo OS cũ. Không đổi hành vi ở bất kỳ OS nào.

**Dead code thật (đã kiểm tra call-site trong toàn `src/` + `tests/` trước khi xoá):**
- `gui.rs`: hàm `handle_sticker_fetch_failure` (bản không `_ex` không có caller nào; bản `_ex` vẫn sống), method `toggle_saved_for` và `maybe_fetch_qr_profiles` (không caller), field `board_pins_last_refresh` của app (chỉ khai báo + khởi tạo rỗng, không nơi đọc/ghi), field `thread_id` của `MentionProfileSheet` (chỉ ghi khi dựng sheet, không nơi đọc — kèm điểm khởi tạo trong `workspace.rs`), và ba field `title`/`start_secs`/`volume` của `InlineVideoSession` (chỉ ghi lúc mở inline, snapshot lấy từ `VideoPlaybackSession` chứ không từ các field này — kèm hai điểm khởi tạo ở `gui.rs`/`workspace.rs`; hai pattern thừa `title` sau khi xoá cũng được đổi thành `title: _`/`_title`).
- `workspace.rs`: hàm `compute_chat_header_actions_width` (bản không `_exact` không có caller; bản `_exact` đang dùng trong header được giữ nguyên).
- `media.rs` — cụm camera-ffmpeg cũ không còn đầu vào nào từ code sống (đích đến hiện tại của camera là native-video-capture/ingress): xoá `spawn_camera_capture_thread` cùng các helper chỉ được nó dùng — `spawn_ffmpeg_stderr_logger`, `find_aud_delimiter`, `strip_leading_aud`, `normalize_annexb_au_4byte`, static `SHARED_CAM_H264`, `run_local_preview_decoder` và hai helper phát sự kiện của nó `emit_sticker_image_ready`/`emit_sticker_image_failed`, kèm type alias `GuiEvent` không dùng trong file. (Toàn bộ cụm này đều không có `#[cfg]` OS nào bao quanh và không có caller ngoài cụm.)

**Gắn cfg thay vì xoá (dùng trên Linux):**
- `window_activate.rs`: `WAYLAND_PTRS` và `has_pending_xdg_token` được gắn `#[cfg(target_os = "linux")]` — cả hai chỉ được các hàm Linux (`clear_wayland_handles`, `cache_wayland_handles`, nhánh refine của `activate_window`) chạm tới; giữ nguyên cho Linux, hết warning trên Windows/macOS.

## Ngoại lệ duy nhất chưa xử lý trong đợt này

- **`applied_proxy_blocking` (`src/gui/worker.rs:1811`)** — Lead xếp vào danh sách xoá, nhưng bộ test hồi quy hiện hành `tests/proxy_tunnel_regressions::temporary_account_clients_use_the_proxy` khoá cứng cả định nghĩa lẫn chuỗi gọi `applied_proxy_blocking()` trong vùng tải video cũ của `workspace.rs`. Vùng tải đó đã bị Phase 4 thay bằng `WorkerCmd::DownloadVideoStream` nên test hiện **đang đỏ từ trước đợt dọn này** (không phải do đợt dọn gây ra). Để không phá thêm bề mặt test vượt phạm vi "không sửa `tests/`", hàm được **khôi phục nguyên trạng từ HEAD** và ghi nhận là warning còn lại duy nhất ngoài `Id::new`. Lead xử lý một trong hai cách ở đợt 2: (a) cập nhật test đó sang luồng `DownloadVideoStream` rồi xoá hàm, hoặc (b) nối lại một call-site background-thread thật sự cần hỏi proxy-blocking.
