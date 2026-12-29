# Báo cáo — Sprint 12: Release CI trỏ đúng repo `Fin12n/zlite` và branding `Zalo Lite`

- **Tên nhiệm vụ:** Sprint 12 — Cập nhật `.github/workflows/ci-release.yml` để Release tự động dùng `github.repository` thay cho repo hard-code `ctdoteam1110/ctdozlite`, và đặt tên release là `Zalo Lite <tag>`.
- **Thời gian hoàn tất:** 22:03:29 — Thứ Ba, ngày 29 tháng 12 năm 2026
- **Người thực hiện:** OpenCode (Senior Developer), theo phân công của Lead Developer (Antigravity)
- **Kiểm chứng:** chỉ sửa YAML — không chạy `cargo check`, không `git commit`/`git push`.

## 1. `.github/workflows/ci-release.yml` — step `Generate SHA256SUMS.txt & latest.json update manifest`

- Đổi `repo = "https://github.com/ctdoteam1110/ctdozlite"` → `repo = f"https://github.com/{os.environ['GITHUB_REPOSITORY']}"`. Manifest `latest.json` (repository, release_url, browser_download_url) giờ trỏ theo repo thực thi workflow (`Fin12n/zlite`).

## 2. `.github/workflows/ci-release.yml` — step `Prepare release notes from CHANGELOG`

- Link `CAI_DAT.md` và `TINH_NANG.md` đổi từ `https://github.com/ctdoteam1110/ctdozlite/blob/main/docs/...` sang `https://github.com/${GITHUB_REPOSITORY}/blob/main/docs/...` (sau review: dùng `printf '...%s...' "$GITHUB_REPOSITORY"` để bash thực sự expand biến trong nháy đơn).

## 3. `.github/workflows/ci-release.yml` — step `Create GitHub Release`

- `name: ctdozlite ${{ needs.prepare.outputs.tag_name }}` → `name: Zalo Lite ${{ needs.prepare.outputs.tag_name }}`.
