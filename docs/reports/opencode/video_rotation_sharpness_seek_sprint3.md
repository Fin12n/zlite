# Báo cáo — Sprint 3: Fix xoay video dọc, tăng độ nét ảnh video & tua mượt tức thì

- **Tên nhiệm vụ:** Sprint 3 — Fix 3 vấn đề thực tế từ user test: (1) Video quay dọc bị xoay ngang 90° & bóp méo tỷ lệ, (2) Ảnh hơi mờ, (3) Tua chưa mượt (không cập nhật hình ngay khi kéo/pause)
- **Thời gian hoàn tất:** 17:14:41 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:**
  - `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) — **0 errors, 0 warnings**, exit 0.
  - `cargo test --locked --lib` — **124 passed, 0 failed**.
  - `cargo test --locked --test video_preview_and_viewer_regressions` — **18 passed, 0 failed**.
  - `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6 PASS (không thêm comment `//`), R10 PASS (không thêm `#[allow]`); duy nhất R11 FAIL do `re-notes/` local có từ trước.
- **Tuân thủ:** không tạo/sửa file test trong `tests/`, không thêm `#[cfg(test)]` trong `src/`, không `git commit`/`git push`.

## 1. `src/video_player.rs`

### Xoay video theo `MF_MT_VIDEO_ROTATION`
- `MfProbe`: thêm `rotation_deg: u32`.
- `open_mf_reader`:
  - Import `MF_MT_VIDEO_ROTATION`.
  - Lưu `native_video_mt` của stream video trước khi `SetCurrentMediaType`; đọc rotation từ native type trước, fallback sang `cur` nếu native không có (`GetUINT32(&MF_MT_VIDEO_ROTATION)`), mặc định `0`.
  - Chuẩn hoá rotation thực tế về `0 | 90 | 180 | 270` (dải 45° quanh mỗi mốc).
  - Lưu `rotation_deg` vào `MfProbe`.
- `VideoPlaybackSession::open` (Windows MF): khi `rotation_deg` là `90` hoặc `270`, tính kích thước decode bằng `target_decode_dimensions(probe.height, probe.width, max_edge)` để output khớp chiều dọc thật.
- Thêm hàm public `bgra_stride_to_color_image_rotated(src, sw, sh, stride, dw, dh, rotation_deg)`:
  - Chuẩn hoá rotation về `0/90/180/270`; kích thước hiệu dụng `(eff_w, eff_h)` đổi chỗ cho 90/270.
  - `0`: giữ nguyên đường nhanh 1:1 `chunks_exact(4)` và đường scale `sx_map` cũ.
  - `180`: `sx = sw - 1 - ex`, `sy = sh - 1 - ey`.
  - `90`: `sx = ey`, `sy = sh - 1 - ex`; `270`: `sx = sw - 1 - ey`, `sy = ex`.
  - Vẫn đọc trực tiếp 1-pass từ `&[u8]` buffer locked, không copy trung gian, không `.get()` trong vòng lặp `x`; kiểm tra biên từng hàng bằng `checked_add` + `row_end <= src.len()` (90/270 precompute row base kèm sentinel invalid).
  - Hỗ trợ `stride < 0` (bottom-up) nhất quán qua `src_row_index`.
- `bgra_stride_to_color_image(...)` hiện gọi `bgra_stride_to_color_image_rotated(..., 0)` để giữ tương thích test cũ.
- `mf_sample_to_color_image` nhận thêm `rotation_deg: u32` và gọi bản rotated; các call site trong MF thread truyền `probe.rotation_deg` và fallback kích thước theo chiều xoay.

### Seek mượt tức thì (kể cả khi Pause)
- Trong `spawn_mf_thread`, ngay sau `if let Some(s) = seek_req`:
  - Gọi `mf_apply_seek(&reader, s)`, xoá `audio_buffer`, reset anchor/skip/FPS/state.
  - Decode **fast preview frame** ngay lập tức kể cả khi `playing == false`: đọc trực tiếp từ `probe.video_stream_index`, tối đa 12 frame; dừng khi gặp frame có `ts >= s - 0.15s`; nếu có `seek_req` mới hoặc stop thì huỷ preview; upload frame gần nhất vào `frame_slot`, cập nhật `position_secs`/`last_frame_pos`/`anchor` và gọi `ctx.request_repaint()`.
- `VideoPlaybackSession::seek`: **không xoá** `*lock_recover(&self.frame_slot) = None` ở cả nhánh MF lẫn nhánh ffmpeg — frame cũ được giữ tới khi frame mới thay thế để không nháy trống.

## 2. Nâng độ nét ảnh video
- `src/gui/modals.rs` — `ensure_viewer_video`: `max_edge` tăng lên `1080` (debug) và `1440` (release).
- `src/gui/workspace.rs` — inline preview `VideoPlaybackSession::open`: `max_edge` từ `420` lên `640`.
- `src/gui.rs` — inline preview trong `GuiEvent::VideoDownloadReady`: `max_edge` từ `420` lên `640`.

## 3. Live-scrub khi kéo seekbar — `src/gui/modals.rs`
- Thêm `video_seek_release: bool`.
- Khi `seek_resp.drag_started() || dragged() || clicked()`:
  - Luôn cập nhật `self.viewer_video_seek_drag = Some(f)`.
  - Nếu `drag_stopped()` hoặc `clicked()`: phát `video_seek_to = Some(f * dur)` và bật `video_seek_release`.
  - Nếu đang kéo: throttle bằng egui temp memory `Id::unique("viewer_video_scrub_emit")` lưu `Instant`, phát `video_seek_to` tối đa mỗi `120ms` (và phát ngay khi `drag_started`) để khung hình cập nhật live.
  - Chỉ clear `self.viewer_video_seek_drag = None` sau khi seek khi `video_seek_release` (tức `drag_stopped`/`clicked`), không clear giữa lúc đang kéo.
- Nhánh `drag_stopped()` không kèm dragged/clicked vẫn `.take()` vị trí kéo và seek như cũ.

## File đã sửa
- `src/video_player.rs` — rotation MF, `bgra_stride_to_color_image_rotated`, kích thước decode xoay, fast preview frame khi seek, giữ frame cũ khi seek.
- `src/gui/modals.rs` — `max_edge` viewer 1080/1440, live-scrub throttle 120ms + giữ drag state tới khi thả/click.
- `src/gui/workspace.rs` — inline `max_edge` 640.
- `src/gui.rs` — inline `max_edge` 640.
- `docs/reports/opencode/video_rotation_sharpness_seek_sprint3.md` — báo cáo này.
