# Báo cáo — Sprint 4 & 5: ABR Độ nét video thích ứng theo mạng + Nâng cấp Link Preview

- **Tên nhiệm vụ:** Sprint 4 & 5 — (A) Độ nét video thích ứng theo tốc độ mạng kiểu YouTube (ABR + Quality Selector) và (B) Sửa & nâng cấp toàn diện Link Preview (Open Graph, relative URL, YouTube/Shorts oEmbed, hiển thị card).
- **Thời gian hoàn tất:** 17:36:26 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:**
  - `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) — **0 errors, 0 warnings**, exit 0.
  - `cargo test --locked --lib` — **124 passed, 0 failed**.
  - `cargo test --locked --test video_preview_and_viewer_regressions` — **20 passed, 0 failed** (bao gồm test mới cho ABR/quality tiers, YouTube ID, relative OG image).
  - `cargo test --locked --test test_message_forward` — **7 passed, 0 failed**.
  - `cargo test --locked --test video_quality_regressions` — **7 passed, 0 failed**.
  - `cargo test --locked --no-run` — toàn bộ test targets compile sạch.
  - `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6 PASS (không thêm comment `//` thừa), R10 PASS (không thêm `#[allow]`); duy nhất R11 FAIL do `re-notes/` local có từ trước.
- **Tuân thủ:** không tạo/sửa file test trong `tests/`, không thêm `#[cfg(test)]` trong `src/`, không thêm `#[allow(...)]`, không `git commit`/`git push`.

## PHẦN A — ABR & Quality Selector

### `src/video_player.rs`
- Thêm `pub enum VideoQualityPreset { Auto, P360, P480, P720, P1080 }` với `#[derive(Clone, Copy, Debug, PartialEq, Eq)]`:
  - `pub fn max_edge(self) -> u32`: `P360 => 640`, `P480 => 854`, `P720 => 1280`, `P1080 => 1920`, `Auto => recommended_max_edge_for_kbps(estimated_network_bandwidth_kbps())`.
  - `pub fn height_label(self) -> &'static str`: `360p`, `480p`, `720p`, `1080p`, `Auto`.
  - `pub fn next(self) -> Self`: vòng `Auto → P1080 → P720 → P480 → P360 → Auto`.
  - Helper nội bộ `code()` / `from_code()` (0=Auto, 1=P360, 2=P480, 3=P720, 4=P1080).
- Đo băng thông toàn cục:
  - `static NETWORK_BANDWIDTH_KBPS_BITS: AtomicU64` lưu `f64` bits.
  - `pub fn record_network_bandwidth_kbps(sample_kbps: f64)`: bỏ qua nếu `<= 0.0` hoặc `!is_finite()`; cập nhật EMA `0.35 * sample + 0.65 * prev`.
  - `pub fn estimated_network_bandwidth_kbps() -> f64`: trả `0.0` nếu chưa có mẫu / giá trị không hợp lệ.
  - `pub fn recommended_quality_for_kbps(kbps: f64)`: `<= 0` -> `P720`; `< 1_200` -> `P360`; `< 3_000` -> `P480`; `< 6_500` -> `P720`; `>= 6_500` -> `P1080`.
  - `pub fn recommended_max_edge_for_kbps(kbps: f64) -> u32`: `recommended_quality_for_kbps(kbps).max_edge()`.
- `VideoPlaybackSession`:
  - Trường mới `quality_preset_code: Arc<AtomicU32>` khởi tạo `0` (Auto).
  - `pub fn set_quality_preset(&mut self, preset: VideoQualityPreset)`.
- `VideoPlaybackSnapshot`: thêm `quality_preset`, `effective_quality_label`, `network_mbps = (estimated_network_bandwidth_kbps() / 1000.0) as f32`.
  - `effective_quality_label`: preset cố định -> nhãn preset; `Auto` -> nếu `rendered_fps > 0 && < 15` hiển thị `"480p"` (khớp cap 854), ngược lại nhãn của `recommended_quality_for_kbps(est)`.
- Helper `effective_decode_dims(src_w, src_h, rotation_deg, preset_code, rendered_fps)`:
  - Đổi chỗ `eff_w/eff_h` khi xoay 90/270.
  - Lấy `target_edge = preset.max_edge()`; nếu `Auto` và `rendered_fps > 0.0 && rendered_fps < 15.0` thì `target_edge = target_edge.min(854)`.
  - Trả `target_decode_dimensions(eff_w, eff_h, target_edge)`.
- `spawn_mf_thread`: capture `quality_preset_code`; ở mỗi frame video (cả nhánh fast-preview khi seek lẫn nhánh phát bình thường) tính `(out_w, out_h) = effective_decode_dims(...)` động rồi truyền vào `mf_sample_to_color_image` — đổi độ nét có hiệu lực LIVE không dừng video.

### `src/gui/worker.rs`
- `WorkerCmd::DownloadVideoStream`:
  - Đặt `let started = std::time::Instant::now();` ngay trước vòng lặp đọc chunk.
  - Sau khi đọc xong, nếu `stream_err.is_none() && downloaded > 0`: `elapsed_ms = started.elapsed().as_millis().max(1) as f64`, `kbps = (downloaded as f64 * 8.0) / elapsed_ms`, gọi `crate::video_player::record_network_bandwidth_kbps(kbps)`.

### `src/gui/modals.rs`
- `VideoViewerControlRects`: thêm `pub quality_r: egui::Rect`.
- `layout_video_viewer_controls`:
  - Nhánh 2 tầng (`height >= 60`): ngưỡng compact đổi `460.0` -> `620.0`; thêm `quality_w` (compact `66.0`, normal `96.0`); thu gọn nhẹ các nút compact để nút chất lượng không chồng lấn ở bar 360px; đặt `quality_r` ngay bên trái `speed_r` (`speed_r.left() - gap - quality_w`).
  - Nhánh legacy (< 60px): `quality_r: blank`.
- Render tầng dưới bar video:
  - Thêm biến `video_quality_to: Option<VideoQualityPreset>`.
  - Nút chất lượng (chỉ vẽ khi `ctrl.quality_r.width() > 0.0`), `Id::unique("viewer_video_quality")`:
    - Label: `Auto` -> `format!("Auto ({})", snap.effective_quality_label)`; preset khác -> `snap.quality_preset.height_label()`.
    - Tooltip: `snap.network_mbps > 0.05` -> `format!("Chất lượng video (Mạng: {:.1} Mbps) · Bấm để đổi", snap.network_mbps)`; còn lại `"Chất lượng video · Bấm để đổi"`.
    - Click -> `video_quality_to = Some(snap.quality_preset.next())`.
  - Sau khối viewer: nếu có `video_quality_to` gọi `sess.set_quality_preset(preset)`.

## PHẦN B — Link Preview

### `src/chat.rs`
- Thêm `pub fn extract_youtube_video_id(url: &str) -> Option<String>`:
  - Parse host bằng `reqwest::Url`: hỗ trợ `youtu.be`, `youtube.com` / `www.` / `m.` / `music.` / `youtube-nocookie.com`; path `/shorts/`, `/embed/`, `/live/`, `/v/`; query `v=`; fallback chuỗi thô khi URL thiếu scheme.
  - Validate ID 11 ký tự `[A-Za-z0-9_-]`. `youtube_video_id()` giữ lại làm wrapper gọi hàm mới để tương thích test cũ.
- Thêm `pub fn parse_html_link_metadata(base_url: &str, html: &str) -> LinkMetadata`:
  - `find_ascii_ci`, `unescape_html_entities` (named entities + numeric thập phân `&#...;` + hex `&#x...;`), `normalize_meta_text` (gộp `\r\n\t`/khoảng trắng thành 1 dấu cách, trim), `parse_tag_attributes` (parse thuộc tính không phụ thuộc thứ tự `property`/`name`/`content`, hỗ trợ nháy đơn/kép/không nháy).
  - Title ưu tiên `og:title` → `twitter:title` → `lark:url:video_title` → `<title>`.
  - Desc ưu tiên `og:description` → `twitter:description` → `description`.
  - Ảnh ưu tiên `og:image:secure_url` → `og:image` → `og:image:url` → `twitter:image` → `twitter:image:src` → `lark:url:video_cover_image_url`; resolve URL tương đối (`/og-image.png`, `assets/cover.jpg`, `//cdn...`) qua `reqwest::Url::parse(base_url).ok().and_then(|b| b.join(&raw).ok())`.
  - `src`: `og:site_name` → `application-name` → domain sạch (bỏ prefix `www.`), fallback `"Liên kết"`.
- `fetch_youtube_oembed(video_url)`: dựng URL `https://www.youtube.com/oembed?url=<encoded>&format=json` bằng `Url::query_pairs_mut().append_pair("url", video_url).append_pair("format", "json")`, trả `(title, author_name, thumbnail_url)`.
- `scrape_opengraph_metadata`: đọc tối đa `262_144` byte HTML rồi gọi `parse_html_link_metadata(url, &html)` (bỏ parser cũ `extract_meta_attr`).
- `parse_link_metadata`:
  - Nếu `extract_youtube_video_id` có kết quả: thử nhanh oEmbed trước; thành công trả ngay `LinkMetadata { url, title, desc: "Kênh: {author}", thumb: oEmbed hoặc fallback https://i.ytimg.com/vi/{vid}/hqdefault.jpg, src: "YouTube" }` cho cả YouTube thường và Shorts.
  - oEmbed lỗi/không có title -> fallback luồng cũ (Zalo parselink + scrape HTML mới đọc 262KB dùng `parse_html_link_metadata`); sau cùng vẫn bù thumb `hqdefault.jpg` và `src = "YouTube"` nếu thiếu.

### `src/gui/messages.rs`
- `desc_opt`: bỏ điều kiện `caption.is_empty()`, thay bằng `*d != caption.trim()` để link gửi kèm lời nhắn vẫn hiển thị mô tả Open Graph.
- Thumbnail link preview compact: bo góc `CornerRadius::same(6)` -> `CornerRadius::same(8)`, thêm viền `ui.painter().rect_stroke(resp.rect, CornerRadius::same(8), Stroke::new(1.0_f32, pal.border.linear_multiply(0.6)), egui::StrokeKind::Inside)`.

## File đã sửa
- `src/video_player.rs` — enum `VideoQualityPreset`, đo băng thông EMA toàn cục, snapshot quality/network, `set_quality_preset`, decode dims động trong `spawn_mf_thread`.
- `src/gui/worker.rs` — đo tốc độ tải trong `WorkerCmd::DownloadVideoStream` và ghi vào bộ đo băng thông.
- `src/gui/modals.rs` — nút chọn chất lượng video cạnh nút tốc độ, bố cục `quality_r`, wiring `set_quality_preset`.
- `src/chat.rs` — `extract_youtube_video_id`, `parse_html_link_metadata`, oEmbed nhanh + fallback HTML 262KB.
- `src/gui/messages.rs` — hiển thị desc link preview khi có caption, thumbnail bo góc 8px + viền mảnh.
- `docs/reports/opencode/video_abr_and_link_preview_sprint4_5.md` — báo cáo này.
