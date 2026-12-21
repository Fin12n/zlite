# Chính sách Bảo mật (Security Policy)

## Phiên bản được hỗ trợ / Supported Versions

| Phiên bản | Hỗ trợ vá bảo mật |
| :--- | :--- |
| `0.1.x` (mới nhất: `v0.1.9`) | ✅ Có |
| `< 0.1.8` | ❌ Vui lòng nâng cấp lên bản mới nhất |

## Báo cáo lỗ hổng bảo mật / Reporting a Vulnerability

**Không mở GitHub Issue công khai** cho lỗ hổng bảo mật (rò rỉ phiên đăng nhập, RCE, lỗi mã hóa `session_vault`, bypass xác thực Local HTTP/MCP API, lỗ hổng giải mã media/call...).

Vui lòng báo cáo riêng tư qua một trong hai kênh sau:

1. **Khuyến nghị — GitHub Private Vulnerability Reporting:**  
   Mở báo cáo kín trực tiếp tại: [Report a vulnerability](https://github.com/ctdoteam1110/ctdozlite/security/advisories/new)
2. **Email dự phòng:** `tienichpc1110@gmail.com` (tiêu đề `[SECURITY] ctdozlite: <mô tả ngắn>`)

### Nội dung nên gửi kèm

- Phiên bản `ctdozlite` (`ctdozlite --version`) và hệ điều hành (Windows / macOS / Linux).
- Bước tái hiện rõ ràng hoặc PoC tối thiểu.
- Mức độ ảnh hưởng dự kiến và đề xuất khắc phục (nếu có).

> **Lưu ý quan trọng về dữ liệu cá nhân:** Tuyệt đối **không** đính kèm tệp `session.json`, `accounts/*.db`, cookie, `zpw_sek`, `zpw_enk`, `imei`, hoặc nhật ký chưa xóa thông tin nhạy cảm vào báo cáo.

## Thời gian phản hồi / Response SLA

- **Xác nhận tiếp nhận:** trong vòng **72 giờ**.
- **Đánh giá & kế hoạch vá:** trong vòng **7 ngày** với lỗi nghiêm trọng (Critical / High).
- **Công bố có trách nhiệm:** phối hợp phát hành bản vá và GitHub Security Advisory trước khi công khai chi tiết kỹ thuật.

## Tài liệu liên quan

- Kiến trúc bảo vệ phiên cục bộ (`session_vault`, DPAPI / AEAD): [SESSION_SECURITY.md](SESSION_SECURITY.md)
- Quy tắc an toàn & bất biến mã nguồn (`R1`–`R13`): [AGENTS.md](AGENTS.md)
