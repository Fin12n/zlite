# Báo cáo — Sprint 1: Tối ưu hiệu năng/FPS phát video + `playback_rate`

- **Tên nhiệm vụ:** Sprint 1 — Tối ưu triệt để hiệu năng & FPS phát video (Preview inline + Full viewer) và bổ sung tốc độ phát (`playback_rate`)
- **Thời gian thực hiện:** 14:14:27 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:** `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) — **0 errors, 0 warnings**, exit 0. `cargo test --locked --lib` — **124 passed, 0 failed**. `cargo test --locked --test video_preview_and_viewer_regressions` — **16 passed, 0 failed**. `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6 PASS (không thêm comment `//`), R10 PASS (không thêm `#[allow]`); duy nhất R11 FAIL do `re-notes/` local có từ trước.
- **Tuân thủ:** không sửa/tạo file test, không `#[cfg(test)]` trong `src/`, không `git commit`/`git push`.

## 1. `src/video_player.rs`

### Snapshot & tốc độ phát
- Thêm vào `VideoPlaybackSnapshot`:
  - `pub playback_rate: f32` (mặc định `1.0`)
  - `pub rendered_fps: f32`
- Thêm field `playback_rate_bits: Arc<AtomicU32>` vào `VideoPlaybackSession`, khởi tạo bằng bits của `1.0_f32`, đọc theo `Ordering::Relaxed`.
- Thêm `pub fn set_playback_rate(&mut self, rate: f32)`: giá trị không hữu hạn → `1.0`; clamp `0.5..=2.0`; làm tròn sạch 2 chữ số thập phân (`(v * 100.0).round() / 100.0`) rồi clamp lại; lưu bits vào atomic.
- `snapshot()` đọc thêm `playback_rate` từ atomic và `rendered_fps` từ `SharedState`.
- `SharedState` thêm `rendered_fps: f32` (khởi tạo `0.0`); helper `record_rendered_frame(state, window_start, frame_count)` đếm số frame đẩy vào `frame_slot`, chốt sau mỗi cửa sổ 500ms và ghi FPS thực vào `SharedState::rendered_fps`. Được gọi ở cả luồng MF lẫn luồng decode ffmpeg (khi upload frame thành công).

### Tối ưu `bgra_stride_to_color_image`
- Tính `row_bytes = sw * 4` một lần ngoài vòng lặp `x`.
- Nhánh `out_w == sw && out_h == sh`: kiểm tra `src_off + row_bytes` <= `src.len()` một lần mỗi hàng bằng `checked_add`, lấy `&src[src_off..row_end]` rồi dùng `chunks_exact(4)` (giữ nguyên đường nhanh).
- Nhánh scale: bỏ hoàn toàn `row_slice.get(sx_byte..sx_byte + 3)` trong vòng lặp `x`; sau khi xác nhận `row_slice.len() >= sw * 4` (qua `row_end <= src.len()`), truy cập trực tiếp `&row_slice[sx_byte..sx_byte + 3]` cho từng pixel. Kết quả màu giữ nguyên (BGRA → RGB).

### Giảm khựng/giật trong `spawn_mf_thread`
- Clone `playback_rate_bits` vào thread MF; mỗi frame đọc rate và clamp `0.5..=2.0`.
- Pacing: `effective_delta = media_delta / rate.max(0.5) as f64`; `target = anchor + Duration::from_secs_f64(effective_delta.min(5.0))`.
- `consecutive_skips: u32`: chỉ bỏ upload khi `media_delta > 0.0 && late_by > Duration::from_millis(65) && consecutive_skips < 1`; tăng khi skip, reset về 0 khi upload.
- Nếu `late_by > Duration::from_millis(200)` (trong nhánh `0 < media_delta < 5.0`) thì reset `anchor = Instant::now(); anchor_pos = frame_pos; consecutive_skips = 0;`.
- Chia thời gian chờ thành lát tối đa `4ms`: vòng `while !remaining.is_zero()` kiểm tra giữa các lát `stop`, `seek_slot.is_some()`, trạng thái đang phát (`playing && !ended`), và nếu có audio stream mà `audio_buffer.len() < 24_000` thì break để vòng ngoài đọc tiếp audio thay vì đứng im. Bỏ hoàn toàn giấc ngủ 1 cục tới 80ms cũ.
- Khi seek: reset `consecutive_skips`, cửa sổ đo FPS và `rendered_fps = 0.0`.

## 2. `src/gui/workspace.rs`
- Xoá đoạn gọi `iv.session.poll_frame()` + `tex.set(...)` trùng lặp bên trong vòng lặp tin nhắn (quanh dòng 11550 cũ); đầu `render_chat_workspace` đã poll frame và cập nhật texture in-place một lần mỗi frame.
- Inline preview `VideoPlaybackSession::open`: `max_edge` từ `480` → `420`.

## 3. `src/gui.rs`
- Inline preview trong `GuiEvent::VideoDownloadReady`: `max_edge` từ `480` → `420`.

## 4. `src/gui/modals.rs`
- `ensure_viewer_video`: `max_edge` theo build — `#[cfg(debug_assertions)] let max_edge = 720;` và `#[cfg(not(debug_assertions))] let max_edge = 1280;` (thay hằng `960`).

## File đã sửa trong nhiệm vụ này
- `src/video_player.rs`
- `src/gui/workspace.rs`
- `src/gui.rs`
- `src/gui/modals.rs`
- `docs/reports/opencode/video_perf_sprint1.md` (báo cáo này)
