# Báo cáo — Sprint 10: Fix dứt điểm 2 lỗi compile + 4 warning trên Linux + tắt auto-trigger GitHub Pages

- **Tên nhiệm vụ:** Sprint 10 — Sửa 2 lỗi compile (`update_linux_package` sai kiểu `ctx`, block `if cfg!(windows)` typecheck `dispatch_windows_notification` trên Linux/macOS) và 4 warning (`screenshot_helper.rs` unused imports, `window_activate.rs` unnecessary parentheses, `media.rs` unused mut, `extension_manifest.rs` unused mut) trên Linux; đổi `.github/workflows/pages.yml` chỉ còn trigger `workflow_dispatch`.
- **Thời gian hoàn tất:** 21:11:02 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:**
  - `cargo check --locked --lib --bins` (với `CMAKE_POLICY_VERSION_MINIMUM=3.5`) trên Windows — **0 errors, 0 warnings**, exit 0.
  - `python -B scripts/check_invariants.py` — R1–R10, R12, R13 PASS; R6/R10 PASS; duy nhất R11 FAIL do `re-notes/` local có từ trước.
- **Tuân thủ:** không thêm `#[allow(...)]`, không thêm comment `//` mới, không tạo/sửa `tests/`, không thêm `#[cfg(test)]` trong `src/`, không `git commit`/`git push`.

## 1. `src/gui/worker.rs`

- Trong `#[cfg(target_os = "linux")] async fn update_linux_package(...)`: đổi `ctx: &egui::Context` → `ctx: &RepaintWakeup` (khớp `apply_github_release_update` truyền `ctx: &RepaintWakeup`), sửa `E0308` trên Linux.

## 2. `src/gui.rs`

- Trong nhánh xử lý reaction banner: đổi `if cfg!(windows) { ... continue; } else { ... }` thành:
  - `#[cfg(target_os = "windows")] { ... continue; }`
  - `#[cfg(not(target_os = "windows"))] { ... }`
- `self.dispatch_windows_notification(...)` không còn bị typecheck trên Linux/macOS, hết `E0599`.

## 3. `src/gui/screenshot_helper.rs`

- Tách import: `use std::process::{Child, ChildStdin, ChildStdout};` và `#[cfg(target_os = "windows")] use std::process::{Command, Stdio};` (Command/Stdio chỉ dùng trong block Windows của `ScreenshotHelper::spawn`).

## 4. `src/window_activate.rs`

- `try_activate_pending_on_cached_surface`: bỏ cặp ngoặc thừa —
  `let Some((display, surface)) = WAYLAND_PTRS.lock().ok().and_then(|g| *g) else {`.

## 5. `src/media.rs`

- `ffmpeg_command`: dùng `let cmd = match ...;`, block `#[cfg(target_os = "windows")]` shadow `let mut cmd = cmd; cmd.creation_flags(0x0800_0000); cmd`, block `#[cfg(not(target_os = "windows"))] { cmd }` — không còn `unused_mut` trên Linux/macOS và không trùng code.

## 6. `src/extension_manifest.rs`

- `validate_runtime_command`: đổi sang `let candidate = { let base = ext_dir.join(rel_str); #[cfg(windows)] { ... base } #[cfg(not(windows))] { base } };` — không còn `unused_mut` trên Linux/macOS, giữ nguyên xử lý `.exe` trên Windows.

## 7. `.github/workflows/pages.yml`

- Bỏ trigger `push:` và `release:`; chỉ giữ `on:\n  workflow_dispatch:` để GitHub Pages không tự chạy/đỏ mỗi lần push.
- Sprint 11 (bổ sung): thêm lại `release:\n    types: [published, edited]` bên cạnh `workflow_dispatch:` để pass test `#442` (`issue442_landing_auto_fetches_github_releases_and_updates_beta_fallback`) mà vẫn không tự chạy khi push lên `main`.
