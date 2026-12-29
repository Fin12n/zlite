# Báo cáo — Sửa 3 khối `#[cfg(test)]` lệch chữ ký sau merge upstream v0.2.1

- **Tên nhiệm vụ:** Sửa 3 khối `#[cfg(test)]` cũ trong `src/` bị lệch chữ ký sau merge upstream v0.2.1 để `cargo test --locked --lib` biên dịch sạch (0 errors, 0 warnings) và pass toàn bộ unit test suite v0.2.1
- **Thời gian thực hiện:** 13:36:23 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:** `cargo test --locked --lib` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) — **0 errors, 0 warnings**, **124 passed; 0 failed; 0 ignored**. `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6 PASS (không thêm comment `//`), R10 PASS (không tăng `#[allow]`, thực tế giảm); duy nhất R11 FAIL do `re-notes/` local có từ trước.
- **Cập nhật kiểm định bổ sung (13:39:06 — Thứ Ba, 29/12/2026):** Lead chạy full `cargo test --locked` báo còn 1 lỗi `assert_eq!(v["pinAct"], 0)` tại `src/poll.rs:543`; thực tế dòng này đã được sửa thành `assert_eq!(v["pinAct"], false)` trong đợt làm trước (dòng 543 hiện tại là `false`). Chạy lại xác nhận `$env:CMAKE_POLICY_VERSION_MINIMUM="3.5"; cargo test --locked --lib poll::p0_poll_tests` — **2 passed; 0 failed; 122 filtered out**, 0 errors, 0 warnings. Không sửa thêm file nào khác trong nhiệm vụ này, không chạm `tests/`, không commit/push.
- **Tuân thủ:** không tạo file test mới trong `tests/`, không thêm `#[allow(...)]` mới, không `git commit`/`git push`.

## 1. Ba khối `#[cfg(test)]` theo phân công

### `src/chat.rs` (~dòng 23919, test `builds_group_mention_body_and_parse`)
- Xoá 5 dòng kiểm tra `parse_group_mentions(...)` cũ (hàm đã bị thay bởi `resolve_outgoing_mentions_for_raw_text` và được phủ trong `tests/group_mention_regressions.rs`).
- Giữ nguyên phần kiểm tra `build_group_mention_body` phía trên.

### `src/gui/messages.rs` (~dòng 11214, `render_chat_bubble` trong test)
- Thêm tham số thứ 27 `UiLang::Vi` vào lời gọi `render_chat_bubble(...)` trong test (khớp chữ ký v0.2.1 có `lang: UiLang`).

### `src/poll.rs` (`mod p0_poll_tests`)
- `CreatePollInput` cập nhật theo struct v0.2.1: bỏ `group_id`, thêm `is_hide_vote_preview: false`.
- Gọi `create_poll_params("123456", &input, "imei-1")` trả thẳng `Value` (bỏ `.unwrap()`); giữ các assert `group_id`, `question`, `options` (trim/lọc rỗng), `is_anonymous`; đổi assert `pinAct` từ `0` sang `false` cho khớp kiểu bool mới của v0.2.1; bỏ block `bad` + `is_err()` vì validation đã chuyển lên `chat::create_poll`.
- Gọi `add_poll_options_params("9001", &[("Bún bò", false)], &[1, 2], "imei-1")` trả `Value`, kiểm tra `add["poll_id"] == 9001`.
- Giữ nguyên test `share_poll_params` và `end_poll_params`.

## 2. Dọn 8 warning phát sinh thêm khi biên dịch `--lib` với `cfg(test)` (để đạt đúng 0 warnings)

Sau khi 3 khối trên biên dịch sạch, `cargo test --locked --lib` còn 8 cảnh báo `dead_code` chỉ xuất hiện ở bản `lib test` trên Windows; đã xử lý:

- `src/feed.rs`: thêm `#[test]` còn thiếu cho `extract_full_avatar_url_supports_string_and_object_shapes` (trước đây là hàm test không được đăng ký) — thành test thứ 124.
- `src/gui.rs`: `reaction_os_notify_payloads` đổi gate `#[cfg(any(not(target_os = "windows"), test))]` → `#[cfg(not(target_os = "windows"))]` (call-site duy nhất vốn chỉ tồn tại trên non-Windows).
- `src/gui/app_lock_ui.rs`: xoá field chết `FieldOutput::first_box_rect` (và giá trị khởi tạo trong `render_pin4_entry`); biến cục bộ `first_box_rect` vẫn được dùng để tính `anchor_pos`.
- `src/os_notify.rs`: nới điều kiện `allow(dead_code)` sẵn có của `escape_osascript` từ `not(any(target_os = "macos", test))` thành `not(target_os = "macos")` (không thêm allow mới); xoá hẳn `escape_powershell_single` không còn caller nào trong `src/` lẫn `tests/`.
- `src/os_theme.rs`: đổi gate 3 hàm chỉ dùng trên Linux (`encode`, `store`, `notify_change`) từ `#[cfg(any(target_os = "linux", test))]` sang `#[cfg(target_os = "linux")]`.

## 3. Tổng kết file đã sửa trong nhiệm vụ này
- `src/chat.rs`, `src/gui/messages.rs`, `src/poll.rs` (3 khối test theo phân công)
- `src/feed.rs`, `src/gui.rs`, `src/gui/app_lock_ui.rs`, `src/os_notify.rs`, `src/os_theme.rs` (dọn 8 warning lib-test còn lại)
- `docs/reports/opencode/fix_v021_merge_unit_tests.md` (báo cáo này)

Ghi chú: working tree còn các thay đổi chưa commit từ nhiệm vụ trước (`src/gui/poll_card.rs`, `src/gui/worker.rs`, `src/gui/workspace.rs`, `src/gui.rs` phần Dwm, `src/gui/messages.rs` phần BubbleAction) và `.agents/` — không thuộc phạm vi nhiệm vụ này và không bị sửa thêm.
