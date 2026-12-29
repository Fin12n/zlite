# Báo cáo — Sprint 7: Tối ưu hóa hiệu năng phát Video (30/60 FPS, hết khựng, hết tụt FPS)

- **Tên nhiệm vụ:** Sprint 7 — Tối ưu hóa triệt để hiệu năng phát Video: bật Hardware Decode + chuyển NV12→RGBA một pass ở `opt-level = 3`, thêm hysteresis cho Auto ABR chống ping-pong 720p↔480p, tôn trọng `max_edge` (inline preview không decode thừa), mở video một lần duy nhất trên worker thread và không join đồng bộ MF thread khi đóng, đồng thời tách CPU frame time / decode ms / pixel format trong Dev Debug & FPS Log.
- **Thời gian hoàn tất:** 18:40:21 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:**
  - `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) — **0 errors, 0 warnings**, exit 0.
  - `cargo test --locked --quiet --lib` — **124 passed, 0 failed**.
  - `cargo test --locked --quiet --test video_preview_and_viewer_regressions` — **26 passed, 0 failed** (bao gồm `phase10_nv12_stride_to_rgba_rotated_converts_colors_angles_and_bad_bounds`, `phase10_auto_abr_hysteresis_prevents_ping_pong_oscillation`, `phase10_mf_hardware_nv12_and_nonblocking_stop_guards`).
  - `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6/R10 PASS; duy nhất R11 FAIL do `re-notes/` local có từ trước.
- **Tuân thủ:** không thêm `#[allow(...)]`, không thêm dòng comment `//` mới, không tạo/sửa file trong `tests/`, không thêm `#[cfg(test)]` trong `src/`, không `git commit`/`git push`.

## 1. Native NV12 → RGBA + Rotation 1-pass — `crates/native-video-codec/src/lib.rs`

- Thêm `pub fn nv12_stride_to_rgba_rotated(src: &[u8], sw: usize, sh: usize, stride: usize, uv_offset: usize, dw: usize, dh: usize, rotation_deg: u32) -> (usize, usize, Vec<u8>)`:
  - Mặt phẳng Y tại `0..uv_offset`, mỗi dòng `stride` bytes; mặt phẳng UV interleaved (`U,V,U,V...`) tại `uv_offset`, mỗi dòng chroma `stride` bytes, cao `sh / 2`.
  - Xoay 0/90/180/270 (làm tròn góc gần nhất theo bội 45° như helper BGRA), scale sang `(dw, dh)`; `dw == 0`/`dh == 0` dùng kích thước sau xoay.
  - Một pass duy nhất, ánh xạ tọa độ nguồn theo bảng `ex_col`/`ey_row`, chuyển đổi BT.601 limited-range bằng số nguyên:
    - `c = y - 16`, `d = u - 128`, `e = v - 128`
    - `r = ((298*c + 409*e + 128) >> 8).clamp(0, 255)`
    - `g = ((298*c - 100*d - 208*e + 128) >> 8).clamp(0, 255)`
    - `b = ((298*c + 516*d + 128) >> 8).clamp(0, 255)`
    - alpha = 255
  - An toàn biên: mọi phép nhân/cộng dùng `saturating_*`; kiểm tra `y_idx < src.len()`, `uv_offset < src.len()`, `uv_idx + 1 < src.len()`, `cy < chroma_h`; trả `(1, 1, vec![0,0,0,0])` khi `sw==0 || sh==0 || stride==0 || out_w==0 || out_h==0`; không panic với `src` ngắn hoặc `uv_offset` ngoài biên.
  - Biên dịch trong crate `ctdozlite-native-video-codec` đã được đặt `opt-level = 3` cho profile `dev` từ Sprint 6.

## 2. Hardware Decode + NV12 ưu tiên — `src/video_player.rs`

- Thêm `enum MfPixelFormat { Nv12, Rgb32 }` và field `pixel_format: MfPixelFormat` vào `MfProbe`; `MfProbe` derive `Clone, Copy`.
- Tách `mf_open_attempt(url, attrs, subtype, pixel_format)`: mở `IMFSourceReader`, dò stream video/audio, lấy rotation native, set media type đầu ra theo `subtype`, đọc frame size/fps/stride; stride mặc định theo format (`width` cho NV12, `width * 4` cho RGB32).
- `open_mf_reader`:
  - Tạo `IMFAttributes` capacity 3, đặt `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS = 1` và `MF_LOW_LATENCY = 1`.
  - Thử `mf_open_attempt(..., MFVideoFormat_NV12, MfPixelFormat::Nv12)` trước, **không** bật `MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING`.
  - Nếu thất bại, tạo attributes có thêm `MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING = 1` và mở lại với `MFVideoFormat_RGB32`, `MfPixelFormat::Rgb32`.
- `mf_sample_to_color_image` nhận thêm `pixel_format`:
  - `Nv12`: tính `stride = probe.stride.unsigned_abs().max(sw)`, ước lượng `uv_offset` theo `aligned_h = (len * 2) / (stride * 3)` nếu `aligned_h >= sh && aligned_h <= sh + 64 && aligned_h % 2 == 0`, ngược lại `stride * sh`; gọi `ctdozlite_native_video_codec::nv12_stride_to_rgba_rotated(...)` rồi tạo `ColorImage::from_rgba_unmultiplied`.
  - `Rgb32`: giữ đường `bgra_stride_to_color_image_rotated` như cũ.
  - Trả `None` an toàn khi `ptr` null/len 0 hoặc lock thất bại.

## 3. Hysteresis Auto ABR + tôn trọng `max_edge` — `src/video_player.rs`

- Thêm `pub fn update_auto_abr_hysteresis(currently_downgraded: bool, rendered_fps: f32, low_secs: f32, high_secs: f32) -> bool`:
  - Chưa hạ: chỉ trả `true` khi `rendered_fps > 0.0 && rendered_fps < 14.0 && low_secs >= 2.0`.
  - Đã hạ: chỉ trả `false` khi `rendered_fps >= 24.0 && high_secs >= 5.0`; ngược lại giữ `true`.
- Thêm helper `update_auto_abr_state` (cfg Windows): theo dõi `low_fps_since`/`high_fps_since` bằng `Instant`, reset timer khi fps không còn trong vùng ngưỡng hoặc khi người dùng chọn preset thủ công; ghi `auto_downgraded` vào `SharedState`.
- `effective_decode_dims` đổi chữ ký: `(src_w, src_h, rotation_deg, preset_code, session_max_edge, auto_downgraded)`:
  - `Auto`: `target_edge = preset.max_edge().min(if session_max_edge > 0 { session_max_edge } else { 1920 })`; nếu `auto_downgraded` thì `.min(854)`.
  - `P360/P480/P720/P1080`: dùng đúng `preset.max_edge()` (tôn trọng lựa chọn tay).
- Thêm field `max_edge: u32` vào `VideoPlaybackSession`, lưu giá trị `max_edge` truyền vào `open`; `spawn_mf_thread` capture và truyền vào cả nhánh preview sau seek lẫn nhánh phát bình thường.
- `SharedState` thêm `auto_downgraded: bool`, `last_decode_ms: f32`, `hw_nv12: bool`.
- `VideoPlaybackSnapshot` thêm `pub decode_ms: f32`, `pub pixel_format: &'static str` (`"NV12"` nếu `hw_nv12`, còn lại `"RGB32"`). `effective_quality_label` của `Auto` dùng `auto_downgraded` thay vì fps tức thời để nhãn không nhảy liên tục.
- Đo `decode_ms` bằng `Instant::now()` bao quanh `mf_sample_to_color_image` ở cả preview và normal decode rồi ghi vào `SharedState.last_decode_ms`.

## 4. Mở một lần duy nhất + không block UI khi đóng — `src/video_player.rs`

- Xóa `mf_probe_open` (trước đây mở file lần 1 rồi `spawn_mf_thread` mở lần 2).
- `spawn_mf_thread(&mut self, start_secs: f64) -> Option<MfProbe>`:
  - Tạo worker thread sở hữu `CoInitializeEx`/`MFStartup`; bên trong gọi `open_mf_reader` **một lần duy nhất**, giữ `IMFSourceReader` sống trên chính thread đó và dùng trực tiếp trong decode loop.
  - Gửi `Option<MfProbe>` về `open` qua `sync_channel(1)`; `open` nhận probe để điền `duration/fps/decode_w/decode_h`, set `Ready` và trả session. Nếu mở thất bại (`None`), thread tự `MFShutdown`/`CoUninitialize` và `open` fallback sang FFmpeg.
  - Trong thread, clamp `start_secs` theo duration thật rồi đặt `mf_seek_req`; khởi tạo `hw_nv12`, `last_decode_ms = 0.0`, `auto_downgraded = false` trước khi gửi probe.
  - Khi pause/không phát, giảm sleep từ 12ms xuống 4ms để thread phản hồi `stop` nhanh.
- `stop_threads`: giữ nguyên `stop.store(true, Ordering::SeqCst)`, kill child decode/audio và join decode/audio thread của FFmpeg; với `mf_thread` chỉ `self.mf_thread.take();` để drop `JoinHandle` (detach) — **không** gọi `mf_thread.join()` đồng bộ trên UI thread.
- `play()` cập nhật lời gọi `spawn_mf_thread` theo chữ ký mới (bỏ qua kết quả probe).

## 5. Dev Debug & FPS Log nâng cấp — `src/gui.rs`, `src/gui/modals.rs`

- `src/gui.rs`:
  - Thêm field `pub(super) dev_perf_cpu_ms: std::collections::VecDeque<f32>` vào `ZaloGuiApp`, khởi tạo rỗng trong constructor.
  - Thêm helper `pub fn dev_perf_stats(samples: &VecDeque<f32>) -> (f32, f32, f32)` trả `(avg, p95, max)`.
  - Trong `update_frame`: đo `dev_cpu_ms = dev_frame_now.elapsed()` (từ đầu frame tới cuối phần render UI), đẩy vào `dev_perf_cpu_ms` (giữ tối đa 120 mẫu).
  - Điều kiện spike log đổi thành `dev_cpu_ms > 25.0 || dev_dt_ms > 55.0` (30fps ~33ms không còn bị coi là spike đỏ).
  - Dòng log tóm tắt gồm `CPU {now}ms (avg ... p95 ...)` và `UI {fps} FPS dt {now}ms (avg ... p95 ...)`; phần video thêm `decode {:.1}ms · {NV12|RGB32}`.
- `src/gui/modals.rs`:
  - `render_dev_fps_debug_window` dùng `dev_perf_stats` cho cả `dev_perf_frame_ms` (dt) và `dev_perf_cpu_ms` (CPU).
  - Hiển thị dòng `UI {fps} FPS · dt now/avg/p95/max ms` và dòng `CPU frame now ms · avg ... · p95 ... · max ... ms`.
  - Video Telemetry thêm `Decode: {:.1} ms` và `Format: {pixel_format}` trong dòng thông số; các nút Xóa/Sao chép/Tạm dừng log giữ nguyên.
