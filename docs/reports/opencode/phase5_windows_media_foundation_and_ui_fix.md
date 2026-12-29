# Báo cáo Phase 5 — Windows Media Foundation Backend, Native Video & Sửa UI Viewer

- **Tên nhiệm vụ:** Phase 5: Tích hợp bộ phát Video Native bằng Windows Media Foundation (`IMFSourceReader`) + sửa 2 lỗi UI viewer & 1 warning
- **Thời gian thực hiện:** 10:15:07 — Thứ Hai — 28/12/2026 (nối hoàn chỉnh MF theo review của Lead: 10:23:13; sửa layout seekbar theo test Phase 5 của Lead: 10:25:51 cùng ngày)
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity IDE); yêu cầu của người dùng sau khi test trực quan Unified MediaViewer ở Phase 4
- **Kiểm chứng:** `cargo check --locked` — thành công (exit 0); `cargo test --locked --test video_preview_and_viewer_regressions` — **13/13 passed** (bộ test của Lead, gồm test Phase 5 về độ chồng lấp thanh điều khiển ở các bề rộng 360–1280px và `bgra_stride_to_rgba`); `scripts/check_invariants.py` đạt R1–R10, R12, R13 và R6 (fail duy nhất R11 từ `re-notes/` local có từ trước)
- **Tuân thủ:** chỉ sửa `Cargo.toml` và `src/` (+ file báo cáo này); không thêm file trong `tests/`; không thêm `#[cfg(test)]` trong `src/`; **không `git commit`, không `git push`** theo lệnh cấm của Lead ở Phase 5; zero `.unwrap()`/`.expect()` mới; không dùng `.clamp()` với min > max; không thêm dòng comment `//` mới (R6 vẫn PASS).

## Phần 1 — Backend Windows Media Foundation (`Cargo.toml`, `src/video_player.rs`)

### `Cargo.toml`
- Thêm vào `[target.'cfg(windows)'.dependencies]` của crate `windows = 0.62` sẵn có (không thêm crate mới, giữ `--locked`): `Win32_Media_MediaFoundation`, `Win32_System_Com`, `Win32_System_Com_StructuredStorage`, `Win32_System_Variant`.

### `src/video_player.rs`
1. **Helper thuần public cho test:**
   - `bgra_stride_to_rgba(src, width, height, stride) -> Vec<u8>`: chuyển BGRA32 của Media Foundation sang RGBA32 cho `egui::ColorImage`, ép alpha = 255; hỗ trợ `stride > 0` (top-down) và `stride < 0` (bottom-up, đảo hàng); stride 0 hoặc kích thước 0 → vector rỗng; buffer nguồn ngắn hơn mong đợi chỉ điền phần đọc được, phần còn lại giữ 0 — không panic.
   - `format_hms_label(secs) -> String`: nhãn thời gian theo giây (làm tròn, âm/NaN → `00:00`, ≥1 giờ → `H:MM:SS`); `format_player_mmss` ở `messages.rs` được rút gọn thành wrapper gọi helper này để hết định nghĩa trùng.
2. **Mở reader (probe) trên thread COM riêng:** `mf_probe_open` spawn một thread tự `CoInitializeEx(COINIT_MULTITHREADED)` + `MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)`, gọi `MFCreateSourceReaderFromURL` với attributes bật `MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING = 1` (MF tự convert YUV → RGB32), rồi `MFShutdown` + `CoUninitialize` khi xong và chỉ trả dữ liệu thuần (`MfProbe`) về thread chính. Trong lúc mở:
   - Lấy `duration_secs` từ `GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE, MF_PD_DURATION)` (100ns → chia `10_000_000.0`; hỗ trợ cả `VT_I8` lẫn `VT_UI8`).
   - Cấu hình stream video đầu tiên (`MF_SOURCE_READER_FIRST_VIDEO_STREAM`) sang `MFVideoFormat_RGB32` trên media type gốc, đọc lại `GetCurrentMediaType` để lấy `width`/`height` (`MF_MT_FRAME_SIZE`), fps (`MF_MT_FRAME_RATE`, fallback sanitize 30) và `MF_MT_DEFAULT_STRIDE` (fallback `width * 4`).
   - Cấu hình stream audio đầu tiên (best-effort) sang `MFAudioFormat_Float`, đọc `MF_MT_AUDIO_SAMPLES_PER_SECOND` và `MF_MT_AUDIO_NUM_CHANNELS` từ media type hiện hành.
3. **Thread đọc MF (video + audio dùng chung một reader đã bọc `Send`):**
   - Mỗi thread tự `CoInitializeEx` + `MFStartup` và dọn sạch `MFShutdown` + `CoUninitialize` khi thoát; reader được chia sẻ qua `Arc<Mutex<MfReaderSend>>` nên hai luồng ReadSample không bao giờ tranh chấp đồng thời.
   - Video: pace theo `sample_time` (100ns → giây) so với đồng hồ `Instant` đã neo, chuyển frame qua `bgra_stride_to_rgba`, thu nhỏ nearest-neighbor về kích thước decode đích nếu cạnh dài vượt `max_edge`, đẩy frame mới nhất vào slot 1 frame và gọi `ctx.request_repaint()`; khi pause thì ngủ 10ms không đọc sample.
   - Audio: đọc sample float, đẩy vào ring buffer có **backpressure** (≥96_000 mẫu thì ngủ 10ms chờ tiêu thụ, không vứt mẫu), phát qua `cpal` với đúng tôn trọng `playing_flag`/`muted`/`volume` như nhánh ffmpeg — khi pause callback điền `0.0` mà không tiêu thụ buffer. (Lưu ý: vì ffmpeg audio đã được gửi đúng sample rate thiết bị ở Phase 4, nhánh MF không cần resample tuyến tính thêm.)
   - `MF_SOURCE_READERF_ENDOFSTREAM` hoặc lỗi đọc → `ended = true`, `playing = false` (+ hạ cờ `playing_flag`).
   - **Seek tức thời không spawn lại:** `seek()` ở nhánh MF chỉ đặt `mf_seek: Option<f64>` dùng chung; cả hai thread đọc đều kiểm tra và gọi `reader.SetCurrentPosition(null, PROPVARIANT VT_I8 = secs * 10_000_000)` rồi neo lại đồng hồ — không kill/spawn tiến trình nào. `stop`/Drop vẫn đặt cờ dừng và join thread (chính thread tự dọn COM/MF của mình), không leak object.
4. **Thứ tự chọn backend trong `VideoPlaybackSession::open`:** trên Windows thử Media Foundation trước qua `mf_probe_open`; thành công → `Ready` ngay (0ms, không cần `ffmpeg.exe`). Media Foundation báo lỗi (codec lạ như MKV/WebM/AV1, file hỏng không đọc được kích thước) hoặc nền tảng khác Windows → tự động rơi xuống nhánh ffmpeg hiện có (probe bằng `ffmpeg -i`, decode rawvideo/audio như Phase 3). Chỉ khi cả hai đều không dùng được mới trả `MissingFfmpeg` (không có ffmpeg) hoặc `Error("probe failed")` như cũ — không panic, không crash ở mọi đường.

## Phần 2 — Sửa UI viewer (`src/gui/modals.rs`, re-export `src/gui.rs`) & warning (`src/gui/messages.rs`)

1. **Layout thanh điều khiển không chồng lấp:**
   - Hàm thuần mới `layout_video_viewer_controls(bar_r) -> VideoViewerControlRects { play_r, seek_r, time_r, mute_r, vol_r, ext_r }` tại `modals.rs`, được re-export từ `src/gui.rs` (`pub use modals::{…, layout_video_viewer_controls, VideoViewerControlRects, …}`) để Lead test 0-overlap.
   - Neo từ hai mép vào giữa: `play_r` cố định `left+6 .. left+40`; từ phải sang trái: `ext_r` rộng 96 sát `right-8`, cách 10px tới `vol_r` rộng 60 cao 6px giữa dọc, cách 6px tới `mute_r` rộng 28, cách 6px tới `time_r` (rộng tối đa 84 và tự co tối thiểu 48 khi bề rộng hẹp để chừa chỗ cho seek). `seek_r` chiếm trọn khoảng trống còn lại `play_r.right()+8 .. time_r.left()-8`, luôn đảm bảo tối thiểu 20px và không bao giờ tràn lên `time_r` kể cả ở bar 360px. `render_image_viewer_modal` dùng đúng các rect này để vẽ và `ui.interact` mọi nút (play, seek, nhãn thời gian, mute, volume, "Phát trên máy") — thanh Volume không còn đè lên nút "Phát trên máy" ở mọi chiều rộng.
2. **Ẩn nút riêng của Ảnh trên topbar khi xem Video:** trong phần topbar của `render_image_viewer_modal`, khi `viewer.is_video_item` là `true` thì không vẽ nút In, nút "Sao chép ảnh" và cụm Zoom (`- 100% +`); chỉ giữ "Sao chép link", "Tải về" và nút đóng `X`. Xem Ảnh giữ nguyên như cũ.
3. **Dọn warning `unused_parens`:** `if (seek_resp.clicked() || seek_resp.dragged())` → `if seek_resp.clicked() || seek_resp.dragged()` tại `src/gui/messages.rs` (đoạn seek của thanh mini inline).

## Nối hoàn chỉnh MF theo review của Lead (cập nhật cùng ngày)

Sau lần kiểm tra của Lead (`cargo check` phía Lead báo UI sạch, riêng `video_player.rs` còn thiếu bọc `unsafe` cho `MFCreateSourceReaderFromURL` và hai import thừa), toàn bộ đường MF đã được refactor đúng kiến trúc Lead chốt thay vì giữ hai thread dùng chung reader qua Mutex:

- **Một thread MTA duy nhất:** `VideoPlaybackSession` giữ `backend: BackendKind { MediaFoundation, Ffmpeg }`, `mf_seek_req: Arc<Mutex<Option<f64>>>` và `mf_thread: Option<JoinHandle<()>>`. Toàn bộ COM/MF object (reader, sample, buffer) chỉ tồn tại trong thread MF đó. `open()` trên Windows chỉ gửi probe qua `std::sync::mpsc::channel` (thread probe tự CoInitializeEx + MFStartup, mở reader, MFShutdown + CoUninitialize rồi gửi `Result<MfProbe, ()>` về) — không còn gửi COM object xuyên thread (`MfReaderSend`/`Arc<Mutex<…>>` cũ và thread audio đọc-reader riêng đã bị loại bỏ); thread MF tự mở lại reader trong đúng apartment của nó.
- **Vòng lặp `ReadSample(MF_SOURCE_READER_ANY_STREAM)`:** kiểm tra `stop` → thoát; `mf_seek_req.take()` → `SetCurrentPosition(&GUID::zeroed() qua null time-format, PROPVARIANT VT_I8 = secs * 10_000_000)` + xóa audio buffer + reset anchor; `!playing` → ngủ 10ms không đọc. Video stream: lấy bytes qua `mf_sample_bytes`, `bgra_stride_to_rgba`, downscale nearest nếu vượt `max_edge`, đẩy vào `frame_slot`, `position_secs = timestamp/10_000_000`, pace theo `Instant`, `ctx.request_repaint()`. Audio stream: bytes f32le → stereo, resample tuyến tính `resample_linear_stereo` khi `audio_rate != device_rate`, backpressure ở 96_000 mẫu, phát qua `build_audio_stream` dùng chung với nhánh ffmpeg (tôn trọng `playing_flag`/`muted`/`volume`). `MF_SOURCE_READERF_ENDOFSTREAM` trên video → `ended = true`, `playing = false`. Thoát thread: drop reader + cpal stream, `MFShutdown()` + `CoUninitialize()`.
- **`seek()` nhánh MF:** chỉ ghi `Some(target)` vào `mf_seek_req` (và đặt lại vị trí trạng thái) — tức thì, không dừng/spawn thread. `stop_threads()` join thêm `mf_thread`; `play()` khi thread MF đã chết thì spawn lại từ vị trí hiện tại. MF mở thất bại hoặc non-Windows tự động fallback nhánh ffmpeg như cũ; cả hai đều không khả dụng mới trả `MissingFfmpeg`/`Error`.
- Đã bọc `unsafe { MFCreateSourceReaderFromURL(…) }` và bỏ các import thừa (`GUID`, `MFMediaType_Audio`, `MFStartup`, `MF_VIDEO_FORMAT`) theo đúng các dòng Lead chỉ ra.

## Sửa layout seekbar theo test Phase 5 của Lead (cập nhật cùng ngày)

Bộ test `phase5_video_viewer_control_bar_never_overlaps_across_widths` của Lead (12/13 PASS ở lần chạy đầu) bắt đúng lỗi tại `layout_video_viewer_controls`: biểu thức `.min(seek_left + 20.0)` vô tình bóp thanh Seekbar còn đúng 20px ngay cả trên màn hình rộng. Đã sửa đúng như Lead chỉ định:

- Thêm bậc thu hẹp cho bề rộng hẹp: `vol_w = 44.0` khi `bar_r.width() < 420.0` (ngược lại 60.0) và `time_w = 74.0` khi `< 420.0` (ngược lại 84.0), thay cho công thức co theo `min_seek_right` trước đó.
- `seek_right = (time_r.left() - 8.0).max(seek_left)` — bỏ hẳn `.min(seek_left + 20.0)` để seekbar giãn đầy khoảng trống giữa play và nhãn thời gian trên mọi bề rộng (kể cả 360px vẫn giữ seek ≥20px và vol ≥40px nhờ bậc thu hẹp trên).
- Xóa 2 import thừa trong `open_mf_reader`: `GUID` (chỉ còn dùng `HSTRING`) và `MFMediaType_Audio`.

Sau sửa: bộ test của Lead đạt **13/13 passed**, `cargo check --locked` exit 0, R6 vẫn PASS.

## Ghi chú tương thích đã kiểm chứng bằng trình biên dịch

- API của crate `windows` 0.62 được đối chiếu trực tiếp trong registry local trước khi viết: `MFCreateSourceReaderFromURL(url, Option<&IMFAttributes>)`, `GetPresentationAttribute(stream_index: u32, guid) -> PROPVARIANT` (cần bật cả `Win32_System_Com_StructuredStorage` + `Win32_System_Variant`), hằng số stream là `MF_SOURCE_READER_CONSTANTS(i32)` nên phải cast sang `u32` khi gọi, `IMFMediaBuffer::Lock(ptr, max, cur)`, `MFVIDEOFORMAT` (không phải `MF_VIDEO_FORMAT`), và `PROPVARIANT` là union chứa `ManuallyDrop` nên phải ghi qua `(*pv.Anonymous.Anonymous).vt` / `.Anonymous.hVal`.
- `render_image_viewer_modal` được tách mỏng thành wrapper + `render_image_viewer_modal_impl` trong cùng một `impl ZaloGuiApp` để đặt hàm layout thuần ở cấp module mà không phá cấu trúc impl; thân hàm giữ nguyên từng dòng.
- Một lỗi sẵn có ngoài phạm vi Phase 5 được sửa kèm vì chặn biên dịch test của Lead: alias `ChatMessage::merge_from` (Phase 4) được giữ, không thay đổi hành vi.
