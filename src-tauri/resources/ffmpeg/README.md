# FFmpeg bundle staging directory

The Windows packaging command runs `scripts/prepare-ffmpeg.ps1` before the UI
build. That script downloads a pinned BtbN LGPL build, verifies its SHA-256,
and stages `ffmpeg.exe`, `LICENSE.txt`, and `SOURCE.txt` in this directory.

The generated binary and generated notices are intentionally excluded from Git
because the archive is large. They are included in the NSIS bundle by
`tauri.conf.json`, so end users do not need to install or start FFmpeg.

Pinned build provenance and source links are recorded in the generated
`SOURCE.txt` and in `THIRD_PARTY_NOTICES.md`.
