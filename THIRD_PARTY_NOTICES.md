# Third-Party Notices

AteX Music preserves all upstream attributions and license obligations.

## Upstream Project

- **Mystify** (MIT License) — `https://github.com/Angelydapeely56/Mystify` (base commit `ec85eca`, version `0.8.2`)
- **Rustify** (MIT License) — original contributor copyright retained in [LICENSE](LICENSE).

## Bundled Fonts

- **IBM Plex Sans** (Regular, Medium, SemiBold, Bold) and **IBM Plex Mono** (Regular, Bold)
  - Copyright (c) 2017 IBM Corp. with Reserved Font Name "Plex"
  - License: SIL Open Font License, Version 1.1 (`assets/fonts/OFL-IBM-Plex.txt`)
  - Replaced upstream proprietary `SpotifyMixUI*.ttf` files.

## Bundled Data and Interoperability Resources

- **PlayPlay clean-room resources** — `crates/mystify-core/src/playplay/data/NOTICE.md`
  - Source: SpotiRip-Lossless (`internal/spotifyclean/native`)
  - License: **CC BY-NC-SA 4.0** (non-commercial). Review before commercial redistribution.
- **IPADIC 2.7.0-20070801** (Japanese lyric reading dictionary) — `crates/mystify-core/src/readings/data/NOTICE.md`
  - Copyright Nara Institute of Science and Technology (NAIST) / ICOT Free Software.
- **Unihan Database 16.0.0** (Chinese lyric reading dictionary) — `crates/mystify-core/src/readings/data/NOTICE.md`
  - License: Unicode License v3.
- **Google Cast sign-in helper** — `crates/mystify-core/src/cast/NOTICE.md`
  - Adapted from Spotifast (`MIT License`, Copyright (c) 2026 Carmine Paolino) and Open Screen public Cast root certificates.

## Vendored Crates

- **`vendor/rust-glass`** — Dual-licensed under MIT (`vendor/rust-glass/LICENSE-MIT`) and Apache-2.0 (`vendor/rust-glass/LICENSE-APACHE`).
- **`vendor/symphonia-codec-vorbis`** — Patched `symphonia-codec-vorbis` 0.5.5 without the end-of-decoder clamp.
