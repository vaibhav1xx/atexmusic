# AteX Music Brand Guidelines

AteX Music is a native Windows PC desktop music player. Its identity is designed around studio-hardware precision: flat geometry, OLED dark surfaces, a single cyan signal accent, and zero decorative effects.

## Mark and Wordmark

All brand marks are hand-authored flat SVGs with no gradients, blur, glow, or rasterized assets.

| File | Purpose |
| --- | --- |
| `assets/brand/logo.svg` | Horizontal lockup (AX monogram + custom AteX wordmark) |
| `assets/brand/logo-mark.svg` | Standalone AX monogram on `#07090E` rounded tile |
| `assets/brand/logo-mark-transparent.svg` | Standalone AX monogram without tile background |
| `assets/brand/wordmark.svg` | Custom geometric AteX wordmark (`A`, `t`, `e`, `X`) |
| `assets/brand/logo-mono-light.svg` | Single-color `#F4F7FB` lockup for dark backgrounds |
| `assets/brand/logo-mono-dark.svg` | Single-color `#07090E` lockup for light backgrounds |
| `assets/brand/logo-mark-mono-light.svg` | Single-color `#F4F7FB` AX monogram |
| `assets/brand/logo-mark-mono-dark.svg` | Single-color `#07090E` AX monogram |
| `assets/atexmusic.ico` | Multi-size Windows icon (16, 24, 32, 48, 64, 128, 256 px) |
| `assets/icon-64.png` | Window and tray icon (64x64) |
| `assets/logo-256.png` | In-app welcome/setup mark (256x256) |
| `assets/icon-1024.png` | Master high-resolution app icon (1024x1024) |

### Construction

- **A**: Symmetric architectural legs on a 64x64 grid. The crossbar is replaced by a short horizontal playback needle in `#00E5FF` pointing right into the X.
- **X**: Solid descending stroke intersected by a floating ascending stroke separated by a uniform parallel diagonal cut.
- **AteX wordmark**: Outlined geometric paths (uppercase `A`, lowercase `t`/`e`, uppercase `X`) matching the monogram proportions.

### Clearspace and Minimum Size

- Minimum clearspace: equal to the height of the playback needle (1/4 of the cap height) on all sides.
- Minimum mark size: **16x16 px** (Windows taskbar/favicon `.ico`).
- Minimum lockup width: **120 px**.

## Color System

| Token | Hex | Role |
| --- | --- | --- |
| Background | `#07090E` | Primary OLED window and page background |
| Panel | `#0D111A` | Sidebar, top bar, footer, and docked panels |
| Raised | `#131926` | Cards, inputs, dialogs, and buttons |
| Hover | `#1B2334` | Hover background state |
| Border | `#222C3F` | Hairline dividers and container borders |
| Text | `#F4F7FB` | Primary text (18.5:1 on `#07090E`) |
| Muted | `#9EA9BC` | Secondary text (8.1:1 on `#07090E`) |
| Faint | `#828FA4` | Metadata and tertiary hints (5.9:1 on `#07090E`) |
| Accent | `#00E5FF` | Single interactive signal accent (12.8:1 on `#07090E`) |
| Ink | `#07090E` | Text/icon color placed on `#00E5FF` fills (12.8:1) |
| Alert | `#FF5C77` | Semantic heart/error indicator only |

## Typography

Two open-licensed (SIL OFL 1.1) type families from IBM Plex:

- **UI and Display**: `IBM Plex Sans` (400, 500, 600, 700), Latin and Cyrillic coverage.
- **Monospace**: `IBM Plex Mono` (400, 700), used for timestamps, bitrates, shortcuts, checksums, and build info.

Spacing uses a strict 4px base scale: `4 / 8 / 12 / 16 / 24 / 32 / 48 / 64`.

## Usage Rules

- Do not add gradients, drop shadows, glows, vinyl rings, headphones, music notes, or waveforms to the logo.
- Do not change the playback needle angle or close the diagonal cut in the X.
- Do not place the full-color mark over busy imagery without the `#07090E` tile.
- Do not use opacity fading for button hover states; shift background or border color immediately.
