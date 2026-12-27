# Quality and Security Audit: AteX Music 0.8.2

Audit performed on fresh upstream Mystify 0.8.2 (`ec85eca`), targeting Windows PC (`x86_64-pc-windows-msvc`) only.

## Architecture Preservation

- Internal Rust workspace crates (`mystify-proto`, `mystify-core`, `mystify-audio`, `mystify-player`, `mystify`) and vendored `rust-glass` remain intact to preserve 100% of Mystify's playback, lyrics, casting, local file, history, equalizer, and extension logic.
- Output binary is `AteXMusic.exe`. All user-facing UI strings, Windows metadata, registry keys, shortcuts, mutex, profile path, and all 13 translation catalogs are rebranded to **AteX Music**.
- Extension API exposes `global.AteX` while keeping `global.Mystify` and `global.Stopify` aliases for backwards compatibility with existing scripts.

## Findings and Fixes

| Severity | Finding | File(s) | Status |
| --- | --- | --- | --- |
| High | Upstream profile migration and single-instance mutex (`Local\Stopify.Player.v1`, `mystify`/`stopify` exe match) could collide with or terminate an existing Mystify install and hijack its `%LOCALAPPDATA%` folder. | `crates/mystify/src/instance.rs`, `crates/mystify-core/src/user_data.rs`, `crates/mystify/src/setup/install.rs` | Fixed: isolated to `Local\AteXMusic.Player.v1`, `atexmusic` exe match, and `%LOCALAPPDATA%\atexmusic`. |
| High | Fail-open `unwrap_or_default()` on hardened extension HTTP client silently fell back to an unrestricted client (no DNS guard, no redirect guard, no proxy) and had no request timeout. | `crates/mystify/src/extensions/mod.rs` | Fixed: returns `Result<reqwest::Client, &'static str>` (fails closed) with 10s connect and 30s request timeouts. |
| Medium | Auto-updater pointed to upstream `Angelydapeely56/Mystify`, did not restrict download/checksum redirect hosts or URLs to trusted GitHub HTTPS endpoints, and did not cap `SHA256SUMS.txt` download size. | `crates/mystify/src/updater.rs` | Fixed: targets `vaibhav1xx/atexmusic`, enforces HTTPS-only custom redirect allowlist, validates asset/checksum URLs, caps checksum download to 64 KB. |
| Medium | Local LAN casting HTTP server used non-constant-time token comparison and relied solely on `HashMap::get` without rejecting traversal characters. | `crates/mystify-core/src/cast/media_server.rs` | Fixed: uses constant-time byte comparison (`ct_eq`) and rejects `/`, `\`, and `..` in keys. |
| Medium | Bundled proprietary `SpotifyMixUI*.ttf` fonts presented redistribution licensing risk. | `assets/fonts/`, `crates/mystify/src/main.rs`, `crates/mystify/src/themes.rs` | Fixed: replaced with SIL OFL 1.1 `IBM Plex Sans` and `IBM Plex Mono` (`OFL-IBM-Plex.txt`). |
| Medium | Keyboard focus rings were wired in UI code but `ctx.theme.focus_ring` defaulted to `false` and was never turned on. | `crates/mystify/src/main.rs`, `crates/mystify/src/setup.rs` | Fixed: enabled `ctx.theme.focus_ring = true` in main app and installer. |
| Low | Diagnostic `eprintln!` calls ran unconditionally in release builds. | `crates/mystify/src/changes.rs`, `crates/mystify/src/chrome.rs`, `crates/mystify/src/instance.rs` | Fixed: gated behind `#[cfg(debug_assertions)]`. |
| Low | Legacy purple/floral icon, purple gradient bars, purple default palette, and green default accents conflicted with the flat studio OLED design direction. | `assets/brand/*`, `assets/atexmusic.ico`, `ui_kit.rs`, `css.rs`, `skin.rs`, `themes.rs`, `themes/editor.rs`, `setup.rs`, `setup/drives.rs`, `mini.rs`, `mix_ui.rs`, `dj/mark.rs`, `spotify.rs`, `listening/picture.rs` | Fixed: hand-authored flat AX monogram + AteX wordmark, `#07090E` OLED background, `#00E5FF` cyan accent. |
| Low | `.gitignore` only ignored `/target/` and `/dist/`, missing `.env*`, keys, keystores, logs, and `site/` build artifacts. | `.gitignore`, `.env.example` | Fixed. |
| Low | Upstream repo contained `.github/FUNDING.yml`, `.github/workflows/anti-spam.yml`, and `.claude/` unrelated files, and README contradicted 0.8.2 changelog on DLNA/UPnP support. | `.github/*`, `README.md` | Fixed. |

## Security Checklist Status

| Control | Status | Notes |
| --- | --- | --- |
| Hardcoded API keys / secrets / tokens | Checked | Regex scan found zero private keys, GitHub/cloud tokens, or hardcoded secrets. Spotify OAuth public `client_id` (`65b70807...`) is standard PKCE/device-flow client identification required for Spotify login. |
| Environment variable audit | Checked | No required runtime secret env vars; optional dev/CI vars documented in `.env.example`. |
| Backend server / account DB / admin / payments | N/A | Desktop app has no developer backend, account database, admin panel, or payment system. |
| Webview CSP | N/A | Native Rust GPU app (`rust-glass`), no embedded browser/webview. Marketing site sets strict CSP via `site/public/_headers`. |
| External input & URL validation | Checked | `updater.rs`, `extensions/mod.rs`, `cast/upnp/xml.rs`, `proxy.rs`, and `lyrics.rs` enforce scheme/host/IP/size restrictions. |
| Local token & credential storage | Checked | Windows DPAPI encryption (`login/dpapi.rs`) for session and proxy credentials. |
| Release build logging/devtools | Checked | `#![windows_subsystem = "windows"]` in release, no devtools, `eprintln!` gated behind debug assertions. |
| Code signing | Open item | Windows binaries are unsigned (no commercial EV certificate). SHA-256 checksums are published in `SHA256SUMS.txt`. |
| PlayPlay non-commercial notice | Preserved | `crates/mystify-core/src/playplay/data/NOTICE.md` (CC BY-NC-SA 4.0) retained verbatim and linked from app, README, and site `/licenses`. |
