# AteX Music

A native Windows PC music player in Rust (built on Mystify 0.8.2 and Rustify), with its own GPU interface and no web page inside. `LICENSE` and the `NOTICE.md` files name whose work it builds on; those lines have to stay.

## Releases

Only make a release when the owner asks for one. Merging, finishing a feature or raising a version is not a reason. When they ask:

1. Raise `version` in `Cargo.toml` and let cargo update `Cargo.lock`. New features raise the middle number, fixes the last one.
2. Rewrite `RELEASE_NOTES.md` for this version, in plain words for listeners. The first line is `# AteX Music <version>`. Under `## What's new` goes a list; the first three points of the file also show up in the app after an update, so keep those short. Then, under `## Downloads`, the downloads: `AteXMusic-<version>-Setup.exe` is the installer, `AteXMusic-<version>-Portable.exe` runs without installing, and `SHA256SUMS.txt` has the SHA-256 hashes.
3. Get that into `main`.
4. Run the `Build Windows Release` workflow (`.github/workflows/build-windows.yml`) on `main`. It tests, builds the Windows x64 installer and portable executable, and publishes the release with its tag, checksums, and release notes.
5. Look at the finished release, then give the owner its link.
