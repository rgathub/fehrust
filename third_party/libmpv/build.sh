#!/bin/bash
# Builds an LGPL libmpv-2.dll for x86_64 Windows. Runs inside the container
# from ./Dockerfile; /work is a Docker volume, /out is where results go.
#
# Pinned sources:
#   shinchiro/mpv-winbuild-cmake (MIT): build system for mpv and its deps
#   zhongfly/mpv-winbuild (MIT): build.sh driver and compile-lgpl-libmpv.patch,
#     which builds mpv with -Dgpl=false and FFmpeg without GPL components
set -euo pipefail

WINBUILD_CMAKE_COMMIT=75033c1e5b207aee88d0c44a5839331ba64dfb5d
ZHONGFLY_COMMIT=4b2acbd735cb8ed6501fdcd910e152a84221163f

cd /work
if [ ! -d mpv-winbuild-cmake ]; then
  git clone https://github.com/shinchiro/mpv-winbuild-cmake.git
  git clone https://github.com/zhongfly/mpv-winbuild.git zhongfly
fi
git -C mpv-winbuild-cmake fetch -q origin
git -C mpv-winbuild-cmake checkout -q -f "$WINBUILD_CMAKE_COMMIT"
git -C zhongfly fetch -q origin
git -C zhongfly checkout -q -f "$ZHONGFLY_COMMIT"

cd mpv-winbuild-cmake
git config user.email builder@localhost
git config user.name builder
git am --abort 2>/dev/null || true
git am --3way ../zhongfly/compile-lgpl-libmpv.patch
sed -i '/ccache_conf.in/d' CMakeLists.txt
sed -i '/ccache/d' exec.in
# GNU ld resolves static libraries in order, so ngtcp2's link checks fail when
# its libraries come before the objects (lld, used by upstream's clang builds,
# doesn't care). Pass them as standard libraries, which go at the end.
sed -i "s|\"-DCMAKE_C_FLAGS='-lz -lbrotlienc -lbrotlidec -lbrotlicommon -lzstd -lcrypt32'\"|\"-DCMAKE_C_STANDARD_LIBRARIES='-lssl -lcrypto -lz -lbrotlienc -lbrotlidec -lbrotlicommon -lzstd -lcrypt32 -lws2_32'\"|" packages/ngtcp2.cmake
grep -q CMAKE_C_STANDARD_LIBRARIES packages/ngtcp2.cmake || { echo "ngtcp2 link-order fix did not apply" >&2; exit 1; }

bash ../zhongfly/build.sh -t 64 -c gcc -s true

dev=$(ls release/mpv-dev*x86_64*.7z | head -1)
rm -rf /tmp/dev && mkdir -p /tmp/dev && 7z x -o/tmp/dev "$dev" >/dev/null
mkdir -p /out
cp /tmp/dev/libmpv-2.dll "$dev" /out/
# Evidence that the build is LGPL: mpv's and FFmpeg's own configuration.
grep -h -i -E "gpl|license" build64/mpv-*/meson-logs/meson-log.txt 2>/dev/null | head -50 > /out/mpv-license-config.txt || true
cp build64/packages/ffmpeg-prefix/src/ffmpeg-build/ffbuild/config.log /out/ffmpeg-config.log 2>/dev/null || true
(cd /out && sha256sum libmpv-2.dll > libmpv-2.dll.sha256)
echo "Done: /out/libmpv-2.dll"
