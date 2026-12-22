# Third-party notices

fehrust itself is licensed under the MIT License (see `LICENSE`). Release
packages also include the following third-party component.

## libmpv (`libmpv-2.dll`)

- Used for video playback. fehrust loads `libmpv-2.dll` at runtime from the
  folder containing `fehrust.exe`; it is not linked into `fehrust.exe`.
- libmpv is part of [mpv](https://mpv.io/) and is licensed under the
  **GNU Lesser General Public License, version 2.1 or later (LGPL-2.1+)**.
  The licence text is included as `licenses/LGPL-2.1.txt`.
- It bundles [FFmpeg](https://ffmpeg.org/) libraries (libavcodec, libavformat,
  and others) under the **LGPL**. The DLL is built with mpv's GPL features
  disabled (`-Dgpl=false`) and FFmpeg configured without GPL components
  (no `--enable-gpl`), so the whole DLL is LGPL. FFmpeg is built with
  `--enable-version3`, i.e. under the **LGPL version 3 or later**; its text is
  included as `licenses/LGPL-3.0.txt`, together with `licenses/GPL-3.0.txt`,
  whose terms LGPL-3.0 incorporates.
- The DLL also statically contains other libraries pulled in by the build
  (for example libass, FreeType, HarfBuzz, FriBidi, zlib and others), under
  permissive or LGPL licences. FreeType is used under the FreeType License
  (FTL): portions of this software are copyright © The FreeType Project
  (www.freetype.org). All rights reserved.

### Licence files

Release packages contain a `licenses/` folder next to `libmpv-2.dll`:

- `licenses/LGPL-2.1.txt`, `licenses/LGPL-3.0.txt`, `licenses/GPL-3.0.txt`:
  the GNU licence texts (also in this repository's `licenses/` folder).
- `licenses/<package>/`: the licence, copying and notice files of each
  library bundled in the DLL (mpv, FFmpeg, libass, FreeType, ...), copied
  from that library's source tree by `third_party/libmpv/collect-evidence.sh`
  and published as `libmpv-licenses.zip` on the libmpv release named in
  `third_party/libmpv.lock`.

For ARM64 releases, read `third_party/libmpv-arm64.lock` wherever this file
names `third_party/libmpv.lock`. The ARM64 DLL is built with Clang, not GCC, so
it contains LLVM's runtime libraries (compiler-rt, libunwind, libc++; Apache
License 2.0 with LLVM exceptions) instead of GCC's.

### Versions

The exact mpv and FFmpeg versions and git revisions in the shipped DLL are
recorded as `mpv_version` and `ffmpeg_version` in `third_party/libmpv.lock`
(see `versions.txt` attached to the libmpv release named there, which also
lists the source revisions).

### How the DLL is built

fehrust releases ship a DLL built by this project's own workflow
(`.github/workflows/libmpv.yml`) using the files in `third_party/libmpv/`
(Dockerfile and `build.sh`). The build uses
[shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake)
and the LGPL patch from [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild),
both MIT-licensed, at the commits pinned in `third_party/libmpv.lock`.
The released DLL's SHA-256 is recorded there too, and the build's licence
configuration evidence (`mpv-license-config.txt`, `ffmpeg-config.log`) is
attached to the libmpv release it came from.

### Source code

The complete corresponding source of `libmpv-2.dll` (mpv, FFmpeg and every
library linked into it, with the build recipes and patches) is published as
`libmpv-source.tar.xz` on the libmpv release the DLL came from; its URL and
SHA-256 are in `third_party/libmpv.lock` (`source_url`, `source_sha256`).
`package-revisions.txt` on the same release lists each library's exact git
revision or archive. The list of linked libraries is `linked-packages.txt`.

### Replacing the DLL

Because libmpv is loaded dynamically, you may replace `libmpv-2.dll` in the
fehrust install folder with your own build of libmpv (any build exposing the
libmpv 2.x client API). fehrust needs no other change.
