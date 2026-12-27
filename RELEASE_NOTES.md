# AteX Music 0.8.2

## What's new

- **Rebranded for Windows PC with AteX Music identity:**
  - Replaced the legacy icon and color palette with a hand-authored flat AX monogram, custom AteX wordmark, OLED dark background (#07090E), single cyan accent (#00E5FF), and SIL OFL IBM Plex Sans and Mono typography.
  - Isolated Windows data storage, single-instance mutex, shortcuts, and uninstall metadata under AteX Music so existing installations of other players remain untouched.
- **Security and reliability hardening:**
  - Fixed fail-open network client construction in the sandboxed extension runner and added request timeouts.
  - Hardened the GitHub Releases updater with trusted URL host/path validation, HTTPS-only redirects, and checksum file size caps, and added constant-time token comparison and path traversal guards to the local casting media server.
- **Accessibility and desktop polish:**
  - Enabled visible keyboard focus rings across the main window and Windows installer, gated diagnostic `eprintln!` output behind debug builds, and kept full Mystify 0.8.2 playback, lyrics, casting, EQ, local files, and extension functionality intact.

## Downloads

| File | Use it to |
| --- | --- |
| `AteXMusic-0.8.2-Setup.exe` | Install AteX Music on Windows 10 or 11 (x64) |
| `AteXMusic-0.8.2-Portable.exe` | Run AteX Music without installing (x64) |
| `SHA256SUMS.txt` | Verify the SHA-256 hash of each download |

Windows builds are unsigned. Compare the SHA-256 hash of your download with its entry in `SHA256SUMS.txt` before running it.
