# Báo cáo Phase 2 & 3 — Stream Download MP4, Thumbnail & Engine Phát Video In-App

- **Tên nhiệm vụ:** Phase 2 & 3: Stream Download MP4 & Tối ưu Thumbnail + Engine Phát Video In-App (`src/video_player.rs`)
- **Thời gian thực hiện:** 06:53:33 — Thứ Hai — 28/12/2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity IDE)
- **Kiểm chứng:** `cargo check --locked` — thành công (exit 0, không phát sinh cảnh báo mới); `scripts/check_invariants.py` đạt R1–R10, R12, R13 (fail duy nhất R11 từ thư mục `re-notes/` local có từ trước)
- **Tuân thủ:** chỉ sửa `src/` (+ file báo cáo này); không thêm file trong `tests/`; không thêm `#[cfg(test)]`; không dùng `.unwrap()`/`.expect()` và không dùng `.clamp()` trong code mới; không thêm dòng comment; không thêm crate mới vào `Cargo.toml`.

## Phase 2 — Stream Download MP4 & Tối ưu Thumbnail

### `src/gui/worker.rs`

1. **`WorkerCmd::DownloadVideoStream { url: String, dest_path: PathBuf }`** — variant mới, đặt ngay sau `FetchVideoThumbnail`.
2. **Handler `WorkerCmd::DownloadVideoStream`** (đặt trước nhánh `SendTyping`):
   - Nếu `dest_path` đã tồn tại với `len > 0` → gửi ngay `GuiEvent::VideoDownloadReady`, không tải lại.
   - Tạo thư mục cha nếu cần; file tạm là `<dest_path>.part` (nối chuỗi vào `OsStr`, không thay extension).
   - Dùng reqwest client của session (`session.http`, đã có proxy + cookie như các media request khác như `FetchVideoThumbnail`), kèm header `Referer: CHAT_REFERER`; chỉ chấp nhận HTTP success, khác thì `VideoDownloadFailed` với mã trạng thái.
   - Tải thật theo stream bằng `resp.chunk().await` ghi dần vào file tạm (không dùng `resp.bytes().await`); tuyệt đối không gom toàn bộ vào RAM.
   - Tiến độ: tính `%` qua `crate::video_player::compute_download_percent`, gửi `GuiEvent::VideoDownloadProgress` mỗi khi `%` thay đổi (giới hạn 0..=100 trong helper), kèm `downloaded_bytes` / `total_bytes` (content-length nếu có).
   - Kết thúc: `flush` file rồi `rename` nguyên tử `.part` → `dest_path`; bổ sung progress 100% nếu suy ra được từ content-length mà chunk cuối chưa kịp gửi; gửi `VideoDownloadReady`. Mọi lỗi giữa chừng (mạng/ghi file/flush/rename) đều xóa file `.part` và gửi `VideoDownloadFailed` kèm message lỗi.
3. **`WorkerCmd::FetchVideoThumbnail` — thử trực tiếp trước khi tải file:**
   - Sau khi cache miss và kiểm tra `is_ffmpeg_available()`, chiếm permit của `video_thumb_sem` rồi thử trích frame trực tiếp từ URL bằng `ffmpeg` (qua `crate::media::ffmpeg_command()`, đã có `CREATE_NO_WINDOW` trên Windows): `-ss 00:00:00.500 -i <url> -vframes 1 -f image2pipe -vcodec png pipe:1` (kèm header `Referer` cho CDN), giới hạn bởi `run_bounded_pipe_command` với timeout **8s** và trần output PNG hiện có. Chỉ tốn lượng HTTP range nhỏ thay vì tải cả đầu file.
   - Nếu trích trực tiếp thành công: decode PNG, ghi cache `<key>.png` như luồng cũ, gửi `StickerImageReady` và kết thúc (bỏ qua tải file hoàn toàn).
   - Chỉ khi cách trực tiếp thất bại mới fallback xuống luồng cũ (tải file rồi trích frame đầu), với permit semaphore được giữ xuyên suốt cả hai đường; permit trong `spawn_blocking` trích frame được giữ nguyên cơ chế cũ.
4. **`MAX_VIDEO_THUMB_DOWNLOAD_BYTES`: 32 MB → 8 MB** (giới hạn tải fallback cho thumbnail).

### `src/gui.rs`

1. **`GuiEvent`** — thêm 3 variant mới ngay sau `VideoFramesReady`:
   - `VideoDownloadProgress { url: String, downloaded_bytes: u64, total_bytes: Option<u64>, percent: u8 }`
   - `VideoDownloadReady { url: String, local_path: PathBuf }`
   - `VideoDownloadFailed { url: String, error: String }`
2. **Stub xử lý tạm thời** trong vòng lặp xử lý `GuiEvent` (cạnh nhánh `StickerImageReady`): cả ba variant được gom thành một nhánh rỗng `=> {}` để biên dịch sạch trong lúc chờ nối UI hoàn chỉnh ở Phase 4; không phát sinh cảnh báo biến không dùng.

## Phase 3 — Engine Phát Video In-App

### `src/lib.rs`

- Khai báo `pub mod video_player;` (ngay sau `pub mod store;`).

### `src/video_player.rs` (file mới, dùng lại `crate::media::ffmpeg_command()` / `resolve_ffmpeg_exe()`, `cpal`, `eframe::egui`; không thêm crate)

**Kiểu public:**
- `PlayerBackendStatus { Ready, MissingFfmpeg, Error(String) }` (derive Clone/Debug/PartialEq).
- `VideoPlaybackSnapshot { playing, position_secs, duration_secs, muted, volume, ended, backend }` với đúng các field đã phân công.
- `VideoPlaybackSession` với các method `open`, `poll_frame`, `snapshot`, `play`, `pause`, `toggle_play_pause`, `seek`, `set_muted`, `set_volume`, `stop`.

**Helper thuần (public để Lead viết unit test):**
- `compute_download_percent(downloaded, total) -> u8`: `total` là `None`/0 → 0; ngược lại `floor(downloaded*100/total)` bằng số học `u128` chống tràn, chặn tối đa 100.
- `clamp_seek_secs(target, duration) -> f64`: giá trị không hữu hạn (NaN/inf) hoặc âm → 0; kẹp vào `[0, duration]` (duration không hợp lệ coi như 0). Không dùng `.clamp()` để không vi phạm R2.
- `target_decode_dimensions(src_w, src_h, max_edge) -> (u32, u32)`: giữ tỉ lệ gốc, chỉ thu nhỏ khi cạnh dài vượt `max_edge` (không phóng to), mỗi cạnh làm tròn lên số chẵn chia hết cho 2 cho ffmpeg, tối thiểu 2x2; input 0 được coi như 1 trước khi tính rồi vẫn ra tối thiểu 2x2.

**`VideoPlaybackSession::open(local_path, start_secs, max_edge, muted, volume, ctx)`:**
- Resolve ffmpeg qua `crate::media::resolve_ffmpeg_exe()`; không có ffmpeg → session với `PlayerBackendStatus::MissingFfmpeg`, không spawn thread, không panic.
- Probe metadata bằng cách chạy `ffmpeg -i <file>` (ẩn cửa sổ qua `ffmpeg_command()`, stdout null, stderr pipe) và parse: `Duration: HH:MM:SS.xx`, dòng `Video:` lấy `WxH`, fps từ token `…fps` (fallback `…tbr`), fps được sanitize về khoảng hợp lệ (mặc định 30 nếu hỏng). Probe thất bại (không parse được kích thước) → `PlayerBackendStatus::Error("probe failed")`, không spawn.
- Tính kích thước decode bằng `target_decode_dimensions`, đặt vị trí khởi điểm đã kẹp bằng `clamp_seek_secs`, trạng thái `Ready`, tự phát (playing) rồi spawn hai thread.

**Thread decode video:**
- Spawn `ffmpeg -ss <start> -i <path> -vf scale=<w>:<h> -r <fps> -f rawvideo -pix_fmt rgba pipe:1` (stdin null, stderr null, stdout pipe).
- Đọc đúng `w*h*4` bytes mỗi frame bằng `read_exact`; frame mới nhất ghi vào slot `Arc<Mutex<Option<ColorImage>>>` (ghi đè frame cũ nếu UI chưa đọc — slot không bao giờ phình quá 1 frame/RAM).
- Pace theo đồng hồ thực tế: neo mốc `Instant` + `frame_index/fps`, ngủ tới hạn frame tiếp theo; khi pause thì không đọc (ffmpeg tự chặn khi pipe đầy), neo thời gian được đặt lại lúc phát tiếp để vị trí không nhảy.
- Cập nhật `position_secs` trong shared state sau mỗi frame; EOF/lỗi đọc → `ended = true`, `playing = false`. Sau mỗi frame gọi `ctx.request_repaint()`.
- Child process nằm trong `Arc<Mutex<Option<Child>>>` riêng để session kill được từ bên ngoài (đóng pipe, thread đọc thoát ngay).

**Thread decode audio (best-effort):**
- Spawn `ffmpeg -ss <start> -i <path> -vn -f f32le -ac 2 -ar 48000 pipe:1`; đọc chunk, giải mã `f32le` xâu chuỗi stereo, đẩy vào ring buffer `VecDeque<f32>` giới hạn 192_000 mẫu (2 giây), tràn thì bỏ mẫu cũ nhất ở đầu — không bao giờ phình RAM.
- Dựng output stream `cpal` tại thread này (thiết bị mặc định, cấu hình mặc định của thiết bị), callback kéo mẫu từ ring buffer, nhân với volume từ atomic và tắt tiếng ngay khi `muted`; hết dữ liệu thì phát silence. Không có track âm thanh / không có thiết bị / lỗi dựng stream đều chỉ làm câm tiếng, không ảnh hưởng video.
- Stream bị drop khi thread kết thúc (kể cả khi bị stop vì child bị kill làm pipe đóng).

**Điều khiển & teardown:**
- `play()`: từ trạng thái ended sẽ seek về 0 rồi phát; nếu thread đã dừng thì spawn lại từ vị trí hiện tại. `pause()`, `toggle_play_pause()`: đổi cờ trong shared state (thread tự dừng đọc/phát theo cờ).
- `seek(secs)`: kẹp bằng `clamp_seek_secs`, dừng hai thread (kill child + join), đặt lại vị trí, xóa frame cũ, spawn lại cả video lẫn audio từ vị trí mới.
- `set_muted(bool)` / `set_volume(f32)`: qua `AtomicBool` / `AtomicU32` (volume được sanitize về `[0.0, 1.0]`, giá trị không hữu hạn → 0.0), áp dụng realtime trong callback audio.
- `stop()`: đặt cờ dừng, `kill()` + `wait()` các child ffmpeg qua holder, `join` cả hai thread, đặt `playing = false`; gọi lặp lại vẫn an toàn (handle lấy bằng `take()`).
- `impl Drop`: gọi `stop()` — dừng stream cpal và mọi child process ngay lập tức, không để zombie process.

**Ghi chú tương thích:** crate này không liên kết trực tiếp crate `egui` ở root nên code dùng `eframe::egui::{Context, ColorImage}` (cùng một kiểu với `egui::` trong `src/gui`), và import `cpal::traits::{DeviceTrait, HostTrait, StreamTrait}` theo phiên bản cpal 0.15.3 đang dùng.

## Bổ sung theo review của Lead (cùng ngày 28/12/2026)

Ba lỗi logic được Lead chỉ ra khi review đã được sửa trong `src/video_player.rs`:

1. **Parse FPS có dấu cách:** `parse_ffmpeg_probe_output(text) -> Option<(f64, u32, u32, f64)>` giờ là hàm public (trả về `(duration_secs, width, height, fps)`) và duyệt token theo cặp `(prev, curr)` trên dòng `Video:` — khi `curr == "fps"`/`"tbr"` thì parse `prev`, đồng thời vẫn hỗ trợ dạng dính liền `"30fps"`/`"30tbr"`. `parse_ffmpeg_probe` nội bộ được rút gọn thành wrapper gọi hàm public này.
2. **Audio dừng khi pause:** thêm `playing_flag: Arc<AtomicBool>` vào `VideoPlaybackSession`, được đồng bộ với mọi chuyển đổi trạng thái (`open`, `play`, `pause`, `seek`, `stop`, và khi spawn audio đồng bộ từ `SharedState.playing`). `spawn_audio` truyền cờ này vào `build_audio_stream(buffer, flags, playing)`: khi `!playing`, callback cpal điền `0.0` toàn bộ mà không `pop_front()` (không làm trượt audio); thread đọc pipe audio cũng `sleep(10ms)` và không đọc thêm khi đang pause.
3. **Audio không còn nhảy cóc:** bỏ hoàn toàn cơ chế `buf.drain(..excess)` vứt audio cũ. Thay vào đó, khi độ dài ring buffer `>= 96_000` mẫu (≈1 giây stereo 48kHz), thread đọc `sleep(10ms)` chờ cpal tiêu thụ (backpressure qua pipe của ffmpeg). Trước khi spawn ffmpeg audio, đọc sample rate mặc định của thiết bị output cpal và truyền `-ar <device_sample_rate>` (fallback 48_000 khi không đọc được) để tránh méo tiếng/lệch tốc độ trên thiết bị khác 48kHz.

## Giới hạn đã biết (để Phase 4 xử lý)

- Ba `GuiEvent::VideoDownload*`: đã được nối UI thật trong Phase 4 (xem báo cáo Phase 4), không còn là stub.
- Audio callback vẫn chuyển mẫu theo kênh trực tiếp từ buffer stereo sang cấu hình thiết bị, nhưng ffmpeg giờ xuất đúng sample rate của thiết bị (`-ar <device_sample_rate>`) nên không còn lệch tốc độ do khác tần số lấy mẫu.
- Seek được thực hiện bằng spawn lại tiến trình ffmpeg từ đầu nguồn với `-ss` trước `-i` (tua nhanh, đúng bản chất), có độ trễ spawn lại ngắn mỗi lần seek.
