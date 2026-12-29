# Báo cáo — Sprint 8: Sửa lỗi bong bóng tin nhắn ngắn bị kéo dài 120px

- **Tên nhiệm vụ:** Sprint 8 — Sửa triệt để lỗi bong bóng tin nhắn ngắn (`🥕`, `ok`, ...) vẫn bị kéo dài `120px` do legacy `ts_min_w`/`sender_w`/`marks_w` trong `src/gui/messages.rs`; thêm helper thuần `compute_compact_text_bubble_width` để unit test kiểm chứng.
- **Thời gian hoàn tất:** 19:08:10 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:**
  - `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) — **0 errors, 0 warnings**, exit 0.
  - Helper với `text_w = 18.0, quote_w = 0.0, marks_w = 0.0, h_margin = 10.0, max_text_width = 360.0` → **44.0px** (thay vì 120.0px).
  - `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6/R10 PASS; duy nhất R11 FAIL do `re-notes/` local có từ trước.
- **Tuân thủ:** không thêm `#[allow(...)]`, không thêm comment `//` mới, không tạo/sửa `tests/`, không thêm `#[cfg(test)]` trong `src/`, không `git commit`/`git push`.

## 1. `src/gui/messages.rs`

- Thêm `pub fn compute_compact_text_bubble_width(text_w: f32, quote_w: f32, marks_w: f32, h_margin: f32, max_text_width: f32) -> f32`:
  - Lấy `inner = text_w.max(quote_w).max(marks_w).max(0.0).min(max_text_width.max(0.0))`, `.ceil() + 4.0`, `.min(max_text_width.max(0.0))`.
  - Trả `(content + h_margin.max(0.0) * 2.0).max(44.0)`.
  - Với `text_w = 18.0` (emoji `🥕`) và `h_margin = 10.0` cho ra đúng `44.0px`.
- Trong nhánh đo `content_width` cho tin nhắn text thường (quanh dòng 8316–8350 cũ):
  - Xóa hoàn toàn khối `sender_w` và bỏ `.max(sender_w)` khỏi `content_width` (tên người gửi nhóm được vẽ ngoài `Frame` bong bóng, phía trên bong bóng).
  - Sửa `marks_w`:
    ```rust
    let marks_w = if !drop_reactions && (!msg.reactions.is_empty() || msg.is_starred) {
        78.0_f32
    } else {
        0.0_f32
    };
    ```
    (khi `drop_reactions == true`, reaction badge vẽ ở `footer_rect` bên ngoài bong bóng).
  - Xóa hoàn toàn `ts_min_w` (timestamp pill đã vẽ ngoài bong bóng; `footer_w = total_bubble_w.max(150.0).min(avail_w)` đảm bảo không cắt chữ `17:43 · Đã nhận`).
  - Gọi trực tiếp helper:
    ```rust
    let total_text_w = compute_compact_text_bubble_width(
        text_w,
        quote_w,
        marks_w,
        10.0_f32,
        max_text_width,
    );
    (total_text_w - 20.0_f32).max(0.0)
    ```
    để `content_width` + `h_margin * 2.0` cho ra đúng `44.0px` với `🥕`/`ok`.

## 2. `src/gui.rs`

- Re-export `compute_compact_text_bubble_width` trong `pub use messages::{...}` để Lead Developer gọi `zalo_rust::gui::compute_compact_text_bubble_width` từ unit test.
