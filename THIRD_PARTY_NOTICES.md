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

## Toonflow compatibility connector

Qinglong Story Studio provides an independently implemented, optional
loopback connector and JSON transfer format for interoperability with
[HBAI-Ltd/Toonflow-app](https://github.com/HBAI-Ltd/Toonflow-app).

No Toonflow source code, model or model weights, provider/vendor adapters, or
media assets are copied into or bundled with this repository. The connector
does not install or redistribute Toonflow and is not an official Toonflow
distribution. The Toonflow name is used only to identify the compatible target;
no affiliation with or endorsement by HBAI-Ltd is implied.

Users must obtain and install Toonflow separately. The upstream project states
that Toonflow is released under Apache License 2.0 together with supplemental
commercial terms in its README. Users are responsible for reviewing and
complying with both the upstream license and those supplemental terms before
installing, using, modifying, or distributing Toonflow:

- Upstream repository: https://github.com/HBAI-Ltd/Toonflow-app
- Upstream license: https://github.com/HBAI-Ltd/Toonflow-app/blob/main/LICENSE
- Supplemental terms: https://github.com/HBAI-Ltd/Toonflow-app#%E5%BC%80%E6%BA%90%E5%8D%8F%E8%AE%AE
- API revision reviewed for this connector:
  https://github.com/HBAI-Ltd/Toonflow-app/commit/bc61ec7a1b5df31293b286981a5f4ad4635464ee

For security, the connector accepts only the loopback hosts `localhost`,
`127.0.0.1`, and `::1`. Toonflow credentials and the resulting session token
are used in memory for the current request and are not persisted by Qinglong.
The connector transfers completed novel chapters and character consistency
anchors to the user's locally running Toonflow service; Qinglong itself does
not include an image-generation or video-generation model.
