<p align="center">
  <img src="assets/brand/logo.svg" width="320" alt="AteX Music">
</p>

# AteX Music

A native Windows PC music player built in Rust for your Spotify library and local audio files. No Electron, no Chromium, no embedded webview.

- **Website:** [https://atexmusic.pages.dev/](https://atexmusic.pages.dev/)
- **Target platform:** Windows 10 and Windows 11 (64-bit x64 only)
- **License:** [MIT License](LICENSE) (see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for bundled resources)
- **Upstream base:** [Mystify](https://github.com/Angelydapeely56/Mystify) 0.8.2 (`ec85eca`)

<p align="center">
  <img src="docs/images/home-studio.png" alt="AteX Music Windows Studio dark interface with fictional sample media">
</p>

| Album view | Synced lyrics &amp; Queue |
| --- | --- |
| ![AteX Music album view](docs/images/album-studio.png) | ![AteX Music synced lyrics and queue](docs/images/lyrics-studio.png) |

| Sign-in screen | Windows Setup installer |
| --- | --- |
| ![AteX Music sign-in screen](docs/images/login.png) | ![AteX Music Windows Setup installer](docs/images/setup.png) |

> **Security notice:** Bots on GitHub sometimes post fake PowerShell "installers" or one-line "fixes" in issues and pull requests. **AteX Music does not use a PowerShell installer or setup script.** Only download binaries from [GitHub Releases](https://github.com/vaibhav1xx/atexmusic/releases).

## Features

- **Native Rust GPU interface:** Renders directly on the GPU via vendored `rust-glass` with per-monitor DPI awareness (`PerMonitorV2`), remembered window size and position, startup display picker, mini-player, and system tray controls.
- **Studio dark default:** OLED dark surface (`#07090E`), single cyan accent (`#00E5FF`), SIL OFL `IBM Plex Sans` and `IBM Plex Mono` typography, and visible cyan keyboard focus rings. Optional Ambient Glass layout and live-reloading `custom.css` themes are preserved.
- **Spotify library & local audio:** Sign in via Spotify OAuth 2.0 device flow (some features require Spotify Premium). Play gapless albums, browse full artist discographies, add local PC audio files to playlists, read track/disc tags and folder art, and tune the audio cache limit (`128 MB` to `10 GB`).
- **Audio & EQ:** 6-band or 12-band equalizer with live spectrum, preamp and automatic gain compensation, loudness normalization, smart crossfade up to 12 seconds, sleep fade, auto-pause on device disconnect, and per-output-device volume/EQ profiles.
- **Synced lyrics:** Concurrent lookup from Spotify, LyricsPlus, BiniLyrics, and LRCLIB with word-level timing, backing vocals, click-to-seek, lyric search, copy support, and CJK reading guides.
- **Casting & Connect:** Control AteX Music from other devices via Spotify Connect ("This computer"), or cast to Google Cast, DLNA/UPnP renderers, and Sonos speakers on your private LAN.
- **Library workflow:** Drag tracks to playlists, Liked Songs, or the Queue. Keep Lyrics and Queue side-by-side. Filter playlists (`Ctrl+F`), jump to current track (`Ctrl+J`), undo removals (`Ctrl+Z`), snooze tracks, and use "Play once" requests.
- **Local listening history:** Opt-out local journaling under `%LOCALAPPDATA%\atexmusic\listening\` with Timeline, daily calendar plays, top lists, and shareable PNG recaps.
- **Sandboxed extensions:** Runs user-installed JavaScript extensions inside QuickJS with memory/time limits and explicit `network`, `library`, and `playlists` permissions. Supports `AteX.*`, `Mystify.*`, and a subset of Spicetify APIs.

## Install on Windows

1. Open [GitHub Releases](https://github.com/vaibhav1xx/atexmusic/releases) and download `AteXMusic-0.8.2-Setup.exe` (per-user installer) or `AteXMusic-0.8.2-Portable.exe` (portable).
2. Builds are unsigned. Verify the SHA-256 hash in PowerShell against `SHA256SUMS.txt` on the release page before running:

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\AteXMusic-0.8.2-Setup.exe'
```

3. Run the verified file, sign in with Spotify (or add local music folders), and select **This computer** in Devices for local playback.

AteX Music stores its isolated profile in `%LOCALAPPDATA%\atexmusic` and uses mutex `Local\AteXMusic.Player.v1`, so it does not overwrite or close other installed players.

## Build from source (Windows x64)

Prerequisites: [Rust](https://rustup.rs) (1.90+ stable, MSVC toolchain) and Visual Studio C++ Build Tools.

```cmd
git clone https://github.com/vaibhav1xx/atexmusic.git
cd atexmusic
cargo build --locked --release --target x86_64-pc-windows-msvc -p mystify
```

Output executable: `target\x86_64-pc-windows-msvc\release\AteXMusic.exe`.

To package the installer, portable binary, and `SHA256SUMS.txt`:

```cmd
copy target\x86_64-pc-windows-msvc\release\AteXMusic.exe target\release\AteXMusic.exe
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1
```

### Run tests

```cmd
cargo test --locked -p mystify-core -p mystify-audio -p mystify-player -p mystify
```

### Build the marketing site locally

```cmd
cd site
npm run build
npm run dev
```

Output directory: `site\dist\`. Local preview: `http://127.0.0.1:4321/`.

## Security and privacy summary

- Zero developer backend, zero telemetry, zero analytics, and zero cookies on the marketing site.
- Spotify session tokens and proxy credentials are encrypted at rest using Windows DPAPI.
- Extension HTTP fetches require `https://`, block private/loopback/link-local hosts via DNS validation, enforce redirect limits and timeouts, cap bodies at 4 MB, and fail closed if client creation fails.
- Updater checks `api.github.com/repos/vaibhav1xx/atexmusic/releases/latest`, verifies asset and checksum URLs against trusted HTTPS GitHub hosts, caps checksum downloads at 64 KB, and verifies SHA-256 before launching any update.
- Local casting HTTP server requires an ephemeral 128-bit session token checked in constant time, limits concurrent clients and header size, and rejects path traversal characters.
- Full details: [docs/quality-audit.md](docs/quality-audit.md).

## Documentation

- [Brand identity and design tokens](docs/brand.md)
- [Quality and security audit](docs/quality-audit.md)
- [Changelog](CHANGELOG.md)
- [Third-party notices](THIRD_PARTY_NOTICES.md)
- [Extensions guide](docs/extensions.md) and [Themes guide](docs/themes.md)

## Independent project

AteX Music is an unofficial client and is not affiliated with, endorsed by, or sponsored by Spotify AB. Spotify and its logo are trademarks of Spotify AB. Screenshots use fictional placeholder media and artwork.
