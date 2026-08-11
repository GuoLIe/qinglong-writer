# Third-party notices

Qinglong Story Studio incorporates workflow ideas and adapted prompt concepts
from `worldwonderer/oh-story-claudecode`.

MIT License

Copyright (c) 2025-2026 oh-story-claudecode

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

Upstream source: https://github.com/worldwonderer/oh-story-claudecode
Upstream revision used for this implementation:
`b1e9ddb1c24dc62bda477daa606baf2967ec6922`

## Toonflow (research reference only; not included)

During early product research, the Qinglong maintainers reviewed the publicly
available documentation and behavior of
[HBAI-Ltd/Toonflow-app](https://github.com/HBAI-Ltd/Toonflow-app) at commit
`bc61ec7a1b5df31293b286981a5f4ad4635464ee`. This review was used only for
feature comparison and architectural evaluation.

The current Qinglong video workflow is an independently written
implementation. It does not require users to install or start Toonflow and
does not connect to, link against, modify, package, or redistribute Toonflow.

No Toonflow source code, prompts, frontend or console code, compiled artifacts,
models or model weights, provider adapters, media assets, logos, or branded UI
assets are included in or distributed with Qinglong. The Toonflow name appears
only to record research provenance. No affiliation with or endorsement by
HBAI-Ltd is implied.

Qinglong does not rely on the Toonflow license to license its independently
written implementation. Any future proposal to incorporate or distribute
Toonflow material must undergo a separate license review, including review of
the supplemental commercial terms in the upstream LICENSE and README, before
that material is included.

Research provenance:

- Repository: https://github.com/HBAI-Ltd/Toonflow-app
- Revision reviewed:
  https://github.com/HBAI-Ltd/Toonflow-app/commit/bc61ec7a1b5df31293b286981a5f4ad4635464ee
- License at that revision:
  https://github.com/HBAI-Ltd/Toonflow-app/blob/bc61ec7a1b5df31293b286981a5f4ad4635464ee/LICENSE
- Supplemental terms in the README at that revision:
  https://github.com/HBAI-Ltd/Toonflow-app/blob/bc61ec7a1b5df31293b286981a5f4ad4635464ee#%E5%BC%80%E6%BA%90%E5%8D%8F%E8%AE%AE

## FFmpeg (bundled Windows executable)

The Windows installer bundles a pinned FFmpeg executable as a separate process
for video concatenation and transcoding. Qinglong does not link FFmpeg libraries
into its own executable.

Bundled build identity and integrity:

- Runtime version: `n8.1.2-34-g9b6c8969e0-20260731`
- Build provider: [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds)
- Build release: `autobuild-2026-07-31-14-10`
- Archive: `ffmpeg-n8.1.2-34-g9b6c8969e0-win64-lgpl-8.1.zip`
- Archive SHA-256:
  `089e4169e93b2b3f3acbfced3c0704d24276a225641bdda04d796d28b07a2a38`
- Archive download:
  https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-07-31-14-10/ffmpeg-n8.1.2-34-g9b6c8969e0-win64-lgpl-8.1.zip
- Upstream checksum file:
  https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-07-31-14-10/checksums.sha256

The actual bundled configuration includes `--enable-version3`,
`--disable-libx264`, and `--disable-libx265`. It contains neither
`--enable-gpl` nor `--enable-nonfree`. The packaged `LICENSE.txt` contains the
GNU Lesser General Public License version 3 text. The transcode fallback uses
FFmpeg's native MPEG-4 and AAC encoders and does not require libx264 or libx265.

Corresponding source and reproducible build provenance:

- BtbN build scripts commit:
  https://github.com/BtbN/FFmpeg-Builds/tree/a99e8230eae00d1cee38f23076a7a1f55cd984e2
- FFmpeg source commit:
  https://github.com/FFmpeg/FFmpeg/commit/9b6c8969e05b4f0b29f0f85cd501be6b3e582e6b
- Corresponding FFmpeg source archive:
  https://github.com/FFmpeg/FFmpeg/archive/9b6c8969e05b4f0b29f0f85cd501be6b3e582e6b.zip
- FFmpeg license and legal information: https://ffmpeg.org/legal.html

The packaging step verifies the pinned archive SHA-256 before extracting
`ffmpeg.exe`, then bundles `ffmpeg.exe`, `LICENSE.txt`, and `SOURCE.txt` in the
application resources. `SOURCE.txt` records the same fixed build-script and
FFmpeg-source commits listed above. FFmpeg is a trademark of Fabrice Bellard;
no affiliation with or endorsement by FFmpeg or BtbN is implied.
