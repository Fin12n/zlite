# Báo cáo — Fix 4 compiler warnings sau merge upstream v0.2.1

- **Tên nhiệm vụ:** Fix toàn bộ 4 compiler warnings còn lại sau khi merge upstream v0.2.1 (`ctdozlite`, nhánh local `main`, HEAD `87c9d58`)
- **Thời gian thực hiện:** 13:21:47 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:** `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) — **0 errors, 0 warnings**, exit 0. `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6 PASS (không thêm comment `//`), R10 PASS (không thêm `#[allow(...)]`); duy nhất R11 FAIL do thư mục `re-notes/` local có từ trước.
- **Tuân thủ:** chỉ sửa 5 file trong `src/`; không sửa `tests/`; không thêm file test; không thêm `#[cfg(test)]`; không thêm `#[allow]`; không `git commit`/`git push` (HEAD giữ nguyên `87c9d58`).

## Các file và thay đổi

### 1. `src/gui/messages.rs` — bỏ variant chết `BubbleAction::ScheduleReminder`
- Xoá dòng variant `ScheduleReminder` khỏi `enum BubbleAction` (cạnh `ToggleStar`, trước `EditMessage`).
- Đã kiểm tra `git grep ScheduleReminder`: không còn tham chiếu nào khác trong `src/` hay `tests/`.

### 2. `src/gui/workspace.rs` — bỏ match arm tương ứng
- Xoá toàn bộ arm `BubbleAction::ScheduleReminder => { ... }` (dòng 12081–12093 cũ) trong dispatch của workspace.
- Các field `schedule_draft_text`, `schedule_draft_seeded`, `schedule_editing_id`, `schedule_modal_open` vẫn được modal nhắc hẹn và các hàm `refresh_scheduled_items`/`open_remind_picker` sử dụng nên giữ nguyên, không phát sinh dead_code.

### 3. `src/gui/poll_card.rs` — bỏ 2 field chết của `PollCardState`
- Xoá `pub(crate) add_draft: String`, `pub(crate) show_add_options: bool` và doc comment đi kèm khỏi `struct PollCardState`.
- Chức năng thêm phương án đang chạy bằng cụm field khác (`adding_option_open`, `new_option_draft`, `adding_option`), nên hai field trên không còn nơi đọc/ghi.

### 4. `src/gui/worker.rs` — xoá `applied_proxy_blocking`
- Xoá hàm `pub(super) fn applied_proxy_blocking() -> Option<Option<String>>` cùng doc comment (dòng 1846–1856 cũ).
- **Giữ nguyên** `WorkerCmd::QueryAppliedProxy` và arm xử lý của nó: test `tests/proxy_tunnel_regressions.rs` (dòng 250–252) chủ đích kiểm tra trực tiếp handler này để bảo đảm câu trả lời lấy từ `session_clone.lock().await.proxy_url.clone()` — xoá enum/handler sẽ làm test đỏ. Không còn caller nào của hàm đã xoá trong `src/` lẫn `tests/`.

### 5. `src/gui.rs` — đồng bộ chữ ký `DwmSetWindowAttribute`
- Trong `mod win32_frameless`, extern declaration đổi tham số đầu từ `hwnd: usize` sang `hwnd: *mut std::ffi::c_void`, khớp kiểu `HWND` (`*mut c_void`) của `windows_sys` trong `src/gui/windows_tray.rs` → hết `clashing_extern_declarations`.
- Cast `hwnd as *mut std::ffi::c_void` tại 3 call-site trong `src/gui.rs`: `apply_dwm_frame_and_corners` (~dòng 625), `apply_dwm_dark_mode` (~dòng 639), và call-site trong hàm bo góc popup (~dòng 1135). Cast từ `usize` sang con trỏ có cùng kích thước trên Windows, giá trị handle không đổi.

## Tổng kết diff
`5 files changed, 4 insertions(+), 33 deletions(-)` — không chạm file ngoài `src/` và báo cáo này.
