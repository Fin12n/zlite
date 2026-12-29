# Báo cáo — Sprint 6: Bubble ngắn 44px, tối ưu decode video opt-level 3 và cửa sổ Dev Debug & FPS Log

- **Tên nhiệm vụ:** Sprint 6 — (1) thu gọn bong bóng tin nhắn ngắn từ min 140px xuống 44px kèm footer căn phải, (2) tăng tốc decode pixel video 1080p trong DEV bằng `opt-level = 3` cho `ctdozlite-native-video-codec` và chuyển đổi BGRA→RGBA xoay vòng sang crate native, (3) thêm cửa sổ DEV Debug + FPS Log bật/tắt bằng `F12` hoặc `Ctrl+Shift+I` (kèm telemetry video).
- **Thời gian hoàn tất:** 17:57:21 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:**
  - `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) — **0 errors, 0 warnings**, exit 0.
  - `cargo test --locked --lib` — **124 passed, 0 failed**.
  - `cargo test --locked --quiet` (toàn bộ test targets) — **exit 0, mọi target passed** (bao gồm `video_preview_and_viewer_regressions`: 20 passed).
  - `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6/R10 PASS; duy nhất R11 FAIL do `re-notes/` local có từ trước.
- **Tuân thủ:** không tạo/sửa file test trong `tests/`, không thêm `#[cfg(test)]` trong `src/`, không thêm `#[allow(...)]`, không thêm dòng comment `//` mới, không `git commit`/`git push`. Chỉ thay đổi `src/`, `Cargo.toml`, `crates/native-video-codec/src/lib.rs` và báo cáo này.

## 1. Bubble tin nhắn ngắn — `src/gui/messages.rs`

- Khối tính chiều rộng bong bóng (hàm render bubble):
  - Bổ sung `let has_quote = quote_view.is_some();`.
  - `has_sticker || is_frameless_photo || is_frameless_video` -> giữ `raw_total_bubble_w` (không ép min).
  - `has_interactive_card || is_photo_card || is_video_card || is_file_card || has_quote` -> `raw_total_bubble_w.max(140.0)` (giữ min 140px cho card/quote).
  - Còn lại (tin nhắn ngắn thường) -> `raw_total_bubble_w.max(44.0)` (giảm từ 140px xuống 44px).
  - `content_width = (total_bubble_w - h_margin * 2.0).max(20.0)`.
- Footer tin nhắn gửi đi (`msg.is_outgoing`):
  - `footer_w = total_bubble_w.max(150.0).min(avail_w)`.
  - `left_pad = (avail_w - footer_w - 4.0).max(0.0)`; `footer_rect` rộng `footer_w`.
  - Hàng reactions và hàng time pill đặt trong `Layout::right_to_left(Align::Min)` để căn phải.
- Footer tin nhắn nhận giữ nguyên `total_bubble_w` và căn trái như cũ.

## 2. Tối ưu decode pixel video — `Cargo.toml`, `crates/native-video-codec/src/lib.rs`, `src/video_player.rs`

- `Cargo.toml`:
  - Thêm ngay dưới `[profile.dev.package."*"]`:
    - `[profile.dev.package.ctdozlite-native-video-codec]`
    - `opt-level = 3`
  - Nhờ đó crate codec native (chứa vòng lặp chuyển đổi pixel) được biên dịch opt-level 3 ngay trong profile `dev`.
- `crates/native-video-codec/src/lib.rs`:
  - Thêm `pub fn bgra_stride_to_rgba_rotated(src: &[u8], sw: usize, sh: usize, stride: isize, dw: usize, dh: usize, rotation_deg: u32) -> (usize, usize, Vec<u8>)`.
  - Hỗ trợ `rotation_deg % 360` theo 0/90/180/270 (làm tròn theo góc gần nhất 45° như logic cũ).
  - Hỗ trợ stride âm (ảnh bottom-up) qua `src_row_index`; kiểm tra biên `checked_add`/`row_bytes` trước khi đọc từng hàng, fail-closed (bỏ qua hàng không hợp lệ).
  - Xử lý scale `dw/dh` khác kích thước gốc bằng ánh xạ chỉ số nguồn; một lượt ghi BGRA -> RGBA (alpha = 255); kích thước lẻ/0 trả `(1, 1, vec![0, 0, 0, 0])`.
- `src/video_player.rs`:
  - `pub fn bgra_stride_to_color_image_rotated(...)` giờ gọi `ctdozlite_native_video_codec::bgra_stride_to_rgba_rotated(...)` rồi dựng `eframe::egui::ColorImage::from_rgba_unmultiplied([out_w, out_h], &rgba)`.
  - Toàn bộ vòng lặp chuyển đổi/xoay/scale pixel rời khỏi `video_player.rs`, được biên dịch tối ưu trong crate native; chữ ký và hành vi màu giữ nguyên (pixel alpha 255 tương đương `Color32::from_rgb` cũ).

## 3. Dev Debug & FPS Log — `src/gui.rs`, `src/gui/modals.rs`

- `src/gui.rs`:
  - Thêm các field vào `ZaloGuiApp`:
    - `dev_fps_debug_open: bool`
    - `dev_perf_last_frame: Option<std::time::Instant>`
    - `dev_perf_frame_ms: VecDeque<f32>` (giữ tối đa 120 mẫu)
    - `dev_perf_logs: VecDeque<(String, f32, String)>` (giữ tối đa 150 dòng)
    - `dev_perf_last_log_at: Option<std::time::Instant>`
    - `dev_perf_pause_log: bool`
  - Khởi tạo mặc định trong constructor.
  - Thêm `pub fn is_dev_debug_shortcut(f12: bool, ctrl_or_cmd: bool, shift: bool, key_i: bool) -> bool { f12 || (ctrl_or_cmd && shift && key_i) }`.
  - Trong `update_frame`:
    - Đo `dev_dt_ms` giữa 2 frame, đẩy vào deque, cắt còn 120 mẫu.
    - Khi `cfg!(debug_assertions) || self.dev_mode`: bật/tắt `dev_fps_debug_open` khi `F12` hoặc `i.modifiers.command && i.modifiers.shift && i.key_pressed(Key::I)`.
    - Khi panel mở: ghi log mỗi 1.0 giây hoặc khi frame > 40ms (trừ khi bật `Tạm dừng log`); timestamp `HH:MM:SS.mmm`; tóm tắt gồm UI FPS, avg/p95 ms; nếu có `viewer_video_session` hoặc `active_inline_video` thì thêm video FPS, chất lượng (`Auto (1080p)`/`720p`...), network Mbps.
    - Gọi `self.render_dev_fps_debug_window(ctx, &pal)`.
- `src/gui/modals.rs`:
  - Thêm `pub(super) fn render_dev_fps_debug_window(&mut self, ctx: &egui::Context, pal: &ThemePalette)`:
    - `egui::Window::new("Dev Debug & FPS Log")`, resizable/collapsible, `default_size([560.0, 380.0])`, đồng bộ trạng thái `.open(&mut open)` với field.
    - Hiển thị UI FPS, frame hiện tại/avg/p95/max ms, số texture (`sticker_textures.len()`), Mode (`DEBUG` hoặc `--dev`).
    - Khối Video Telemetry: lấy snapshot từ `viewer_video_session` trước, fallback `active_inline_video`; hiển thị Viewer/Inline, playing/paused, rendered FPS, quality, network Mbps, playback rate, vị trí mm:ss/mm:ss.
    - Toolbar: Xóa log, Sao chép log (`ctx.copy_text` + toast), checkbox Tạm dừng log, số dòng.
    - Danh sách log monospace 11.5, màu xanh <= 22ms, vàng <= 40ms, đỏ > 40ms; `stick_to_bottom(!self.dev_perf_pause_log)`.
