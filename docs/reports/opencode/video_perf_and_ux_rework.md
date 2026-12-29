# Báo cáo tổng hợp — Sprint 1 + Sprint 2: Tối ưu video, Volume dọc inline & Rework UI/UX Full MediaViewer

- **Tên nhiệm vụ:** Sprint 1 (tối ưu hiệu năng/FPS phát video + `playback_rate`) & Sprint 2 (sửa nút Phóng to, thêm thanh Volume dọc cho Video Preview inline, rework toàn diện UI/UX Full MediaViewer)
- **Thời gian hoàn tất:** 14:22:01 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng Sprint 2:**
  - `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) — **0 errors, 0 warnings**, exit 0.
  - `cargo test --locked --lib` — **124 passed, 0 failed**.
  - `cargo test --locked --test video_preview_and_viewer_regressions` — **17 passed, 0 failed**.
  - `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6 PASS (không thêm comment `//`), R10 PASS (không thêm `#[allow]`); duy nhất R11 FAIL do `re-notes/` local có từ trước.
- **Tuân thủ:** không tạo/sửa file test trong `tests/`, không thêm `#[cfg(test)]` trong `src/`, không `git commit`/`git push`.

---

## SPRINT 1 — Tối ưu hiệu năng/FPS phát video + `playback_rate`

### `src/video_player.rs`
- `VideoPlaybackSnapshot`: thêm `pub playback_rate: f32` (mặc định `1.0`) và `pub rendered_fps: f32`.
- `VideoPlaybackSession`: thêm `playback_rate_bits: Arc<AtomicU32>` khởi tạo từ bits của `1.0_f32`; thêm `pub fn set_playback_rate(&mut self, rate: f32)` chuẩn hoá giá trị không hữu hạn về `1.0`, clamp `0.5..=2.0`, làm tròn 2 chữ số thập phân rồi clamp lại; `snapshot()` đọc rate và `rendered_fps`.
- `SharedState`: thêm `rendered_fps: f32`; helper `record_rendered_frame(state, window_start, frame_count)` chốt FPS thực mỗi cửa sổ 500ms, gọi ở luồng MF và ffmpeg decode sau khi upload frame thành công.
- `bgra_stride_to_color_image`: tính `row_bytes` ngoài vòng lặp, kiểm tra `checked_add` + `row_end <= src.len()` một lần mỗi hàng; nhánh scale truy cập trực tiếp `&row_slice[sx_byte..sx_byte + 3]` (bỏ `.get` từng pixel); nhánh 1:1 giữ `chunks_exact(4)`.
- `spawn_mf_thread`: clone `playback_rate_bits`; pacing theo `effective_delta = media_delta / rate.max(0.5) as f64`; `consecutive_skips` chỉ cho skip khi `late_by > 65ms && consecutive_skips < 1`; reset anchor khi `late_by > 200ms`; thay sleep tới 80ms bằng vòng lát tối đa 4ms kiểm tra stop/seek/playing và break khi `audio_buffer.len() < 24_000`; seek reset skip/FPS.

### `src/gui/workspace.rs`
- Xoá block `poll_frame()`/`tex.set` trùng lặp trong vòng lặp tin nhắn.
- Inline preview `VideoPlaybackSession::open`: `max_edge` `480` → `420`.

### `src/gui.rs`
- Inline preview trong `GuiEvent::VideoDownloadReady`: `max_edge` `480` → `420`.

### `src/gui/modals.rs`
- `ensure_viewer_video`: `max_edge` theo build — `720` khi `debug_assertions`, `1280` khi release.

---

## SPRINT 2 — Video Preview inline & Rework UI/UX Full MediaViewer

### `src/gui/messages.rs`
- `InlineVideoView<'a>`: thêm `pub volume: f32`.
- `BubbleAction`: thêm `SetInlineVolume { msg_id: String, volume: f32 }`.
- `render_video_thumb_block`:
  - **Bỏ hẳn** `bar_bg_resp = ui.interact(bar_r, ...)` gọi sau các nút con — nguyên nhân cướp click của `expand_resp` / `mute_resp` / `pp_resp`.
  - Lưu `control_bar_rect: Option<Rect>` và `volume_popup_rect: Option<Rect>`; chỉ mở MediaViewer khi `img_resp.clicked() && !play_clicked` và pointer không nằm trong `control_bar_rect` cũng như `volume_popup_rect`.
  - Nâng `bar_r` lên trên mép dưới thêm `18.0px` khi tin nhắn có reaction (`has_react`) thay vì `6.0px`, tránh reaction badge che nút Phóng to.
  - Thêm thanh chỉnh âm lượng **DỌC** (`vol_popup_r` rộng `28.0`, cao `78.0`, đáy tại `mute_r.top() - 4.0`, căn giữa theo `mute_r.center().x`).
  - Quản lý mở/giữ popup bằng temp memory `Id::unique(("inline_vol_open", &msg.id, msg.ts))` với vùng cầu `mute_r.union(vol_popup_r).expand(6.0)`, để chuột di chuyển từ nút Loa lên popup không bị đóng.
  - Vẽ popup nền `Color32::from_black_alpha(205)` bo góc `8px`, viền `Color32::from_white_alpha(32)`; rãnh dọc rộng `4px` cao `58px`; phần đã lấp `pal.primary` từ đáy lên theo `vol_frac = if muted {0} else { volume.clamp(0,1) }`; knob tròn trắng `r=5.0`.
  - `vol_resp` với `Sense::click_and_drag()` trên `vol_popup_r` (Id `("video_inline_vol_v", &msg.id, msg.ts)`): khi click/kéo, tính `new_vol = ((track_r.bottom() - p.y) / track_r.height().max(1.0)).clamp(0.0, 1.0)` và phát `BubbleAction::SetInlineVolume`.

### `src/gui/workspace.rs`
- Truyền `volume: inline_snapshot.as_ref().map_or(1.0, |s| s.volume)` vào `InlineVideoView`.
- Xử lý `BubbleAction::SetInlineVolume { msg_id, volume }`: nếu đúng video inline đang active, gọi `iv.session.set_volume(volume)`; nếu `volume > 0.0 && iv.muted` thì tự `iv.session.set_muted(false)` và `iv.muted = false`.

### `src/gui/modals.rs`
- `VideoViewerControlRects`: thêm `back5_r`, `fwd5_r`, `speed_r`.
- Thêm helper `viewer_video_control_bar_rect` (cao `66.0px`, nền kính tối).
- `layout_video_viewer_controls`: giữ chữ ký cũ; nhánh `bar_r.height() >= 60.0` bố cục **2 tầng**:
  - Tầng trên: `seek_r` full-width `bar_r.left() + 14.0 .. bar_r.right() - 14.0`, tâm `top + 12.0`, dày `4px` (hit-box khi render cao `18px`).
  - Tầng dưới (`top + 24.0 .. bottom - 4.0`): trái gồm `play_r`, `back5_r`, `fwd5_r`, `mute_r`, `vol_r` (rộng `64px` ở bản thường / `40px` compact), `time_r`; phải gồm `speed_r`, `ext_r`. Tự co kích thước khi `width < 460px`; mọi rect nằm gọn trong `bar_r` và không chồng lấn trên toàn dải `360..1280`.
  - Nhánh `bar_r.height() < 60.0`: giữ nguyên layout 1 tầng cũ để tương thích test hiện có (các field mới trả về rect rỗng tại `bar_r.min`).
- Rework thanh điều khiển MediaViewer trong `render_image_viewer`:
  - Thanh cao `66.0px`, nền `Color32::from_black_alpha(195)`, bo góc `12px`, viền `Color32::from_white_alpha(32)`.
  - Seekbar full-width dày `4px` khi thường / `6px` khi hover/drag, knob tròn trắng `r=5.0` → `7.0` khi hover/drag; khi hover/drag vẽ tooltip pill thời gian dự kiến (`mm:ss`) phía trên con trỏ, kẹp trong biên thanh.
  - Hàng dưới: Play/Pause (`Space`), nút `-5s` / `+5s` (click đặt `video_seek_to` lùi/tới 5 giây, chặn biên), nút loa (`draw_viewer_speaker_icon`, click Mute/Unmute, thêm phím tắt `M` khi `!ctx.egui_wants_keyboard_input()`), thanh volume ngang kèm scrubber knob trắng, nhãn thời gian `mm:ss / mm:ss`.
  - Bên phải: nút tốc độ hiển thị `1x / 1.25x / 1.5x / 2x / 0.5x` từ `snap.playback_rate`, click xoay vòng tốc độ kế tiếp và gọi `sess.set_playback_rate(next_rate)`; nút `Mở ngoài` có icon `lucide::EXTERNAL_LINK` mở trình phát mặc định.
  - **Bỏ hoàn toàn** `ui.interact(bar_r, ...)` sau các nút con; xử lý `bg_resp.clicked()` chỉ toggle/đóng khi pointer không nằm trong `viewer_video_control_bar_rect`.
  - Vẽ vòng tròn đen mờ `60×60` + `draw_icon_play` trắng giữa `img_rect` khi video đang tạm dừng (`cur_is_video && stage_tex.is_some()` và `!snap.playing`).
  - Tăng `bottom_reserve` cho video: `160.0` khi `gallery_len > 1`, `98.0` khi chỉ 1 video.

---

## File đã sửa
- `src/video_player.rs` — Sprint 1: snapshot/playback_rate/rendered_fps, tối ưu BGRA, pacing MF.
- `src/gui/workspace.rs` — Sprint 1+2: bỏ poll trùng, inline max_edge 420, truyền volume và xử lý `SetInlineVolume`.
- `src/gui.rs` — Sprint 1+2: inline max_edge 420.
- `src/gui/messages.rs` — Sprint 2: `InlineVideoView.volume`, `SetInlineVolume`, fix nút Phóng to, thanh volume dọc popup.
- `src/gui/modals.rs` — Sprint 1+2: viewer max_edge 720/1280, rework thanh điều khiển 2 tầng, phím tắt M, center play khi pause, bottom_reserve 160/98.
- `docs/reports/opencode/video_perf_sprint1.md` — báo cáo Sprint 1 (trước đó).
- `docs/reports/opencode/video_perf_and_ux_rework.md` — báo cáo tổng hợp này.
