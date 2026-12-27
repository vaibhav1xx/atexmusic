# Changelog

All notable changes for AteX Music (Windows PC x64) are documented in this file.

## [0.8.2] - 2026-12-27

Base upstream: Mystify 0.8.2 (`ec85eca`).

### Added
- Hand-authored flat SVG brand identity (`assets/brand/logo.svg`, `logo-mark.svg`, `logo-mark-transparent.svg`, `wordmark.svg`, monochrome variants, `docs/brand.md`).
- Multi-size Windows icon (`assets/atexmusic.ico` with 16/24/32/48/64/128/256 px layers) and PNG icons (`icon-64.png`, `logo-256.png`, `icon-1024.png`).
- Static zero-dependency marketing website in `site/` targeting `https://atexmusic.pages.dev/` with Cloudflare Pages security headers (`_headers`).
- Windows CI & manual release workflow (`.github/workflows/build-windows.yml`).
- Quality and security audit report (`docs/quality-audit.md`), `THIRD_PARTY_NOTICES.md`, and `.env.example`.

### Changed
- Rebranded binary (`AteXMusic.exe`), Win32 resources, Setup/Portable packaging, tray labels, autostart registry entry, uninstall registry entry, and all 13 UI translation catalogs to AteX Music.
- Isolated profile storage to `%LOCALAPPDATA%\atexmusic` and single-instance mutex to `Local\AteXMusic.Player.v1` so other installed players are never modified or closed.
- Replaced the purple/floral icon and purple default palette with OLED dark (`#07090E`), studio panel surfaces (`#0D111A` / `#131926` / `#1B2334`), and a single cyan accent (`#00E5FF`).
- Set the flat Studio layout as default while preserving Ambient Glass as an option in Settings.
- Replaced proprietary Spotify Mix font files with SIL OFL 1.1 `IBM Plex Sans` and `IBM Plex Mono`.
- Removed legacy `Stopify-*.exe` packaging output, upstream `.github/FUNDING.yml`, `.github/workflows/anti-spam.yml`, and `.claude/` scratch skills.

### Fixed & Hardened
- Enabled visible keyboard focus rings (`ctx.theme.focus_ring = true`) in both the main window and Setup installer.
- Fixed fail-open HTTP client creation in `crates/mystify/src/extensions/mod.rs` and added 10s connect / 30s request timeouts.
- Hardened `crates/mystify/src/updater.rs` to point at `vaibhav1xx/atexmusic`, validate trusted HTTPS release/checksum URLs, enforce HTTPS-only redirects on GitHub hosts, and cap `SHA256SUMS.txt` downloads at 64 KB.
- Hardened `crates/mystify-core/src/cast/media_server.rs` with constant-time session token comparison (`ct_eq`) and path traversal guards.
- Gated diagnostic `eprintln!` calls behind `cfg!(debug_assertions)` in release builds.
- Tightened `.gitignore` to exclude build outputs, `.env*`, keys, keystores, and temporary scratch folders.
- Fixed documentation inconsistency where upstream README contradicted its own 0.8.2 changelog regarding DLNA/UPnP speaker support.
