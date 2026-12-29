# Báo cáo — Sprint 9: Sửa 3 lỗi GitHub Actions CI (Linux x86_64, ubuntu-22.04, Deploy GitHub Pages)

- **Tên nhiệm vụ:** Sprint 9 — Sửa lỗi compile trên Linux do tham số `_frame` bị đổi tên trong `update_frame`, rà soát các block `#[cfg(target_os = "linux")]`/`#[cfg(target_os = "macos")]`/`#[cfg(not(windows))]`; thêm `#[cfg(target_os = "windows")]` cho các item chỉ dùng trên Windows trong `src/video_player.rs` để hết cảnh báo dead_code trên Linux/macOS; bật `with: enablement: true` cho `actions/configure-pages@v6` trong `.github/workflows/pages.yml`.
- **Thời gian hoàn tất:** 20:28:42 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:**
  - `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) trên Windows — **0 errors, 0 warnings**, exit 0.
  - `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6/R10 PASS; duy nhất R11 FAIL do `re-notes/` local có từ trước.
  - Rà soát tĩnh toàn bộ block `#[cfg(target_os = "linux"|"macos")]` và `#[cfg(not(windows))]` trong `src/gui.rs` và `src/gui/modals.rs`: không còn tham số `_` nào bị tham chiếu trong cfg block.
- **Tuân thủ:** không thêm `#[allow(...)]`, không thêm comment `//` mới, không tạo/sửa `tests/`, không thêm `#[cfg(test)]` trong `src/`, không `git commit`/`git push`.

## 1. `src/gui.rs`

- `fn update_frame(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame)`:
  - Đổi tham số `_frame` → `frame`.
  - Thêm đầu hàm:
    ```rust
    #[cfg(not(target_os = "linux"))]
    let _ = frame;
    ```
  - Nhánh `#[cfg(target_os = "linux")] crate::window_activate::on_ui_frame(ctx, frame);` giờ thấy đúng biến `frame`.
- Rà soát các block cfg Linux/macOS/non-Windows khác:
  - `raw_input_hook` (`_ctx`), `logic` (`_frame`), `clear_color` (`_visuals`), `on_exit` (`_gl`), các stub `#[cfg(not(target_os = "windows"))] focus_main_window_for_screenshot`/`prepare_main_window_for_screenshot`/`handle_frameless_resize` đều không dùng biến gạch dưới trong cfg block; `modals.rs` tương tự (`_class`, `ctx` etc.) không có lỗi ẩn.

## 2. `src/video_player.rs`

- Thêm `#[cfg(target_os = "windows")]` cho `fn effective_decode_dims(...)` (chỉ gọi trong `spawn_mf_thread` trên Windows).
- Thêm `#[cfg(target_os = "windows")]` cho `enum BackendKind` và toàn bộ enum (bỏ `#[cfg]` rải rác trên variant `MediaFoundation`).
- Thêm `#[cfg(target_os = "windows")]` cho:
  - trường `max_edge: u32` của `VideoPlaybackSession` và khởi tạo `max_edge` trong `VideoPlaybackSession::open` Self literal;
  - trường `backend: BackendKind` của `VideoPlaybackSession` và khởi tạo `backend: BackendKind::Ffmpeg`.
- Nhánh FFmpeg (non-Windows) dùng trực tiếp tham số `max_edge` trong `target_decode_dimensions(probe.width, probe.height, max_edge)` thay vì `session.max_edge`, giữ nguyên hành vi và tránh phụ thuộc field chỉ có trên Windows.

## 3. `.github/workflows/pages.yml`

- Step `Setup Pages` (`uses: actions/configure-pages@v6`) thêm:
  ```yaml
  with:
    enablement: true
  ```
  để GitHub Actions tự kích hoạt GitHub Pages nếu repo chưa bật.


## 4. Bổ sung — .github/workflows/native-video-codec.yml (20:32:43 — Thứ Ba, 29/12/2026)

- Đổi runner macos-26 (preview runner bị cancel sau 15 phút trên GitHub Actions free tier) thành macos-15 tại dòng 32 và dòng 58 (giống ci-release.yml đang dùng ổn định).
