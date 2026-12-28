# Báo cáo Phase 4 — Bong bóng Video 2 Vùng Click & Unified MediaViewer

- **Tên nhiệm vụ:** Phase 4: Đại tu UI/UX Bong bóng Video (2 Vùng Click) & Unified MediaViewer (+ sửa 3 lỗi review Phase 2/3 trong `src/video_player.rs`)
- **Thời gian thực hiện:** 07:11:59 — Thứ Hai — 28/12/2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity IDE)
- **Kiểm chứng:** `cargo check --locked` — thành công (exit 0); `cargo test --locked --test video_preview_and_viewer_regressions` — **11/11 passed** (bộ test của Lead); `scripts/check_invariants.py` đạt R1–R10, R12, R13 (fail duy nhất R11 từ `re-notes/` local có từ trước)
- **Tuân thủ:** chỉ sửa `src/` (+ 2 file báo cáo này); không thêm file trong `tests/`; không thêm `#[cfg(test)]` trong `src/`; zero `.unwrap()`/`.expect()` mới.

## Phần A — Sửa 3 lỗi review (`src/video_player.rs`)

Chi tiết đã ghi bổ sung trong `docs/reports/opencode/phase2_3_video_stream_and_engine.md` (mục "Bổ sung theo review của Lead"): parse FPS theo cặp token + export `parse_ffmpeg_probe_output`; cờ `playing_flag: Arc<AtomicBool>` cho audio thread/callback (pause → silence không `pop_front()`, thread đọc ngủ 10ms không đọc pipe); backpressure ở ngưỡng 96_000 mẫu thay cho `drain`, và `-ar <device_sample_rate>` cho ffmpeg audio.

## Phần B — Phase 4: UI/UX Bong bóng Video & Unified MediaViewer

### `src/gui/messages.rs`

1. **Hàm/enum thuần public:** `VideoClickZone { Save, PlayInline, OpenViewer, None }` và `classify_video_click(media_rect, play_rect, save_rect, pos)` với thứ tự ưu tiên Save → PlayInline → OpenViewer → None, để Lead viết test hit-box.
2. **`BubbleAction`:** thêm `PlayVideoInline { msg_id, url, title, thumb_key, duration_ms }` và các action điều khiển inline `ToggleInlineVideo { msg_id }`, `SeekInlineVideo { msg_id, secs }`, `ToggleInlineMute { msg_id }`, `OpenInlineInViewer`; `OpenVideoPlayer` được mở rộng thêm `msg_id: Option<String>` và `duration_ms: Option<u64>` để handover từ inline/player chính xác.
3. **`InlineVideoView`** (truyền từ workspace xuống qua `MessageBodyOpts.inline_video` → `render_attachment_card` → `render_video_card` → `render_video_thumb_block`): gồm `active_msg_id`, `pending_msg_id`, texture live, `playing`, `position_secs`, `duration_secs`, `muted`, `download_percent` — dữ liệu hiển thị thuần, không giữ session trong tầng render.
4. **`render_video_thumb_block`:**
   - **Badge thời lượng** góc trên-trái khi `msg.video_duration_ms.and_then(format_video_duration_ms)` có giá trị: nền đen alpha 150, bo góc 4px, chữ trắng 11.5px (`MM:SS`), không che nút lưu ở góc phải.
   - **Badge tiến độ tải** góc trên-trái (thay vị trí badge thời lượng) dạng vòng cung + `%` khi video đang tải xuống cho inline.
   - **Vòng tròn Play 46x46** ở giữa được đăng ký `ui.interact(pill_r, Id::new(("video_play_inline", &msg.id, msg.ts)), Sense::click())` với tooltip "Phát video tại đây"; khi đang tải inline thì vẽ vòng tiến độ + `%` trong vòng tròn.
   - Phân loại click thực tế bằng tọa độ con trỏ qua `classify_video_click` (save rect của overlay lưu, play rect, media rect) — an toàn kể cả khi các response chồng nhau: nút Play → `PlayVideoInline`; vùng nền (không trúng save/play) → `OpenVideoPlayer`.
   - **Phát inline tại bong bóng:** khi tin nhắn là video inline đang hoạt động, vẽ texture khung hình live thay ảnh tĩnh; khi hover hoặc đang pause, vẽ thanh điều khiển mini dưới khung video (~34px, nền đen mờ): nút Play/Pause, thanh tiến trình nhỏ kéo tua được, nhãn `MM:SS / MM:SS` (qua `format_player_mmss`), nút Mute/Unmute và nút Phóng to phát hành `OpenVideoPlayer` để handover sang Unified MediaViewer.
   - Khi đang pause mà vẫn hover, vòng Play ở giữa đổi thành Pause cho đồng nhất với thanh mini.

### `src/gui.rs`

1. **Mở rộng `GalleryPhoto`**: thêm `is_video: bool`, `video_url: Option<String>`, `duration_ms: Option<u64>`; mọi literal hiện có được bổ sung giá trị mặc định (`false`/`None`) bằng các điểm sửa tương ứng trong `modals.rs`/`workspace.rs`.
2. **Mở rộng `ImageViewerModal`**: thêm `is_video_item: bool`, `video_url: Option<String>`, `duration_ms: Option<u64>`; mọi điểm tạo viewer (ảnh bìa, avatar, feed, media drawer, workspace) được bổ sung `false`/`None`.
3. **State mới của app:** `active_inline_video: Option<InlineVideoSession>` (giữ `VideoPlaybackSession`, texture live, vị trí/mute/volume khởi điểm), `inline_video_downloads: HashMap<String, (downloaded, total, percent)>`, `video_downloads_requested: HashSet<String>`, `pending_inline_video_url: Option<String>`, và nhóm state của viewer-video (`viewer_video_session`, `viewer_video_url`, `viewer_video_tex`, `viewer_video_error`, `viewer_video_seek_drag`, `viewer_video_start_secs`, `viewer_video_muted`). `InlineVideoSession` và helper `cached_video_path(user_uin, url)` (cùng quy ước đặt tên `zlite_video_<md5(url)>.mp4` với luồng cũ ở workspace) được định nghĩa tại đây.
4. **Xử lý `GuiEvent::VideoDownloadProgress/Ready/Failed`:** thay stub rỗng bằng cập nhật thật — ghi `%` vào `inline_video_downloads`; khi `Ready` và url đang chờ inline (`pending_inline_video_url`) thì tự mở `VideoPlaybackSession` inline ngay khi tải xong (đúng kỳ vọng "tự động bắt đầu phát ngay khi tải xong"); khi `Failed` thì dọn map + cờ pending/requested, dừng inline nếu thuộc về url đó, và ghi `viewer_video_error` nếu viewer đang mở đúng url đó.

### `src/gui/workspace.rs`

1. **Poll frame inline mỗi frame** ở đầu `render_chat_workspace`: lấy frame mới nhất từ session inline và upload thành texture (`inline_video_<msg_id>`, qua `keep_texture_alive`) trước khi vẽ danh sách tin nhắn; đồng thời dựng `InlineVideoView` (kèm `pending_msg_id` suy ra từ `pending_inline_video_url`) và truyền xuống `render_chat_bubble` cho mọi bubble.
2. **`BubbleAction::OpenVideoPlayer`:** không còn tạo `VideoPlayerModal` giả cũng không còn tự gọi `open_external_url` bật Windows Media Player. Thay vào đó: nếu đúng video đang phát inline thì dừng inline và handover `position_secs` + `muted`; bắt đầu `WorkerCmd::DownloadVideoStream` nếu chưa có file cục bộ; mở `self.image_viewer` (Unified MediaViewer) với item video hiện tại.
3. **`BubbleAction::PlayVideoInline`:** bấm lại vào video đang inline → toggle play/pause; video khác → dừng inline cũ, mở session inline trực tiếp nếu file đã cache, hoặc đặt `pending_inline_video_url` + bắt đầu download stream nếu chưa có (tự phát khi `VideoDownloadReady` về).
4. **Các action điều khiển inline** (`ToggleInlineVideo`, `SeekInlineVideo`, `ToggleInlineMute`, `OpenInlineInViewer`): áp trực tiếp lên session inline đang khớp `msg_id`; riêng Phóng to đi qua đúng nhánh `OpenVideoPlayer` ở trên để handover vị trí/mute sang viewer.

### `src/gui/modals.rs`

1. **`build_photo_gallery()`:** thu thập cả tin nhắn Ảnh **và** Video theo đúng thứ tự thời gian trong hội thoại. Ảnh giữ nguyên như cũ; video tạo `GalleryPhoto` với `is_video: true`, `video_url = link_url`, `duration_ms = msg.video_duration_ms`, thumbnail lấy từ `link_thumb` (hoặc `link_url` nếu là CDN ảnh) nếu không thì dùng `video_thumb_key(url)` như luồng fetch thumbnail hiện có.
2. **`show_gallery_photo()`:** đồng bộ `is_video_item`/`video_url`/`duration_ms` của viewer theo item mới; khi chuyển sang ảnh thì chỉ request HD cho ảnh, khi chuyển sang video thì không request HD ảnh mà để luồng video trong viewer tự xử lý tải/phát; neighbor prefetch giữ nguyên cho thumbnail.
3. **Unified MediaViewer (`render_image_viewer_modal`):** giữ nguyên topbar, mũi tên Trái/Phải, strip thumbnail và cơ chế đóng như cũ. Khi item đang xem là video:
   - **Đang tải stream:** hiện thumbnail (hoặc nền trống) kèm text `⏳ Đang tải video… XX%`; skirt tiến độ được cập nhật realtime từ `GuiEvent::VideoDownloadProgress` qua `inline_video_downloads`.
   - **Đã có file cục bộ:** tự khởi tạo `VideoPlaybackSession` một lần cho đúng URL (giữ `viewer_video_url` để không mở lại mỗi frame), poll frame mới mỗi frame vẽ vào trung tâm stage thay cho ảnh tĩnh; vị trí/mute handover từ inline được áp dụng qua `viewer_video_start_secs`/`viewer_video_muted` ngay lần mở đầu.
   - **Thanh điều khiển kiểu Zalo PC** dưới video: nút Play/Pause (bấm được cả phím `Space` khi không đang gõ chữ), thanh seekbar kéo/tua được (kéo thả mới seek thật khi thả chuột, nhãn thời gian hiển thị theo vị trí đang kéo), nhãn `MM:SS / MM:SS`, nút Mute/Unmute kèm thanh trượt Volume 0–100%, và nút phụ "Mở trình phát máy" — `open_external_url` chỉ được gọi khi người dùng chủ động bấm nút này.
   - **`MissingFfmpeg`/lỗi backend:** hiện thông báo tiếng Việt thân thiện kèm nút "Mở trình phát máy"; lỗi tải (`viewer_video_error`) hiển thị nguyên nhân. `Esc`/nút Đóng/chuyển item đều dừng sạch `VideoPlaybackSession` của viewer (biến `viewer_video_session` được drop có chủ đích tại các điểm đóng/chuyển).
   - Trong strip thumbnail, item video có thêm icon Play nhỏ ở góc để phân biệt với ảnh.
4. **`request_video_download(url)`** (helper tại `modals.rs`): dựng đường dẫn cache bằng `cached_video_path`, bỏ qua nếu file đã tồn tại hoặc url đã có trong `video_downloads_requested`, ngược lại gửi `WorkerCmd::DownloadVideoStream` — dùng chung cho cả inline lẫn viewer.

### `src/chat.rs` (phụ trợ cho test của Lead)

- Thêm alias mỏng `ChatMessage::merge_from(&mut self, incoming) -> bool` gọi `merge_message_metadata` (hàm merge sẵn có từ Phase 1) để bộ test hồi quy của Lead gọi đúng tên hàm đã kỳ vọng; hành vi merge giữ nguyên.

## Giới hạn đã biết

- Seek trong cả inline lẫn viewer đều dừng và spawn lại tiến trình ffmpeg từ vị trí đích (`-ss` trước `-i` ở Phase 3) nên có độ trễ khởi động lại ngắn mỗi lần tua.
- Âm thanh vẫn được chuyển mẫu theo kênh trực tiếp (Phase 3 đã sửa để ffmpeg xuất đúng sample rate thiết bị); thiết bị mặc định thay đổi giữa chừng không được theo dõi lại cho tới lần mở session sau.
- Thumbnail của item video trong gallery dùng lại luồng ảnh tĩnh sẵn có (link_thumb/CDN hoặc frame ffmpeg qua `FetchVideoThumbnail`); video chưa có thumbnail nào sẽ hiện nền trống trong strip cho tới khi frame đầu được trích.
