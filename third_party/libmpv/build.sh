#!/bin/bash
# Builds an LGPL libmpv-2.dll for x86_64 or ARM64 Windows. Runs inside the
# container from ./Dockerfile; /work is a Docker volume, /out is where results go.
#
# Usage: build.sh [x86_64|arm64] [all|toolchain]
#   x86_64 is built with GCC. The build system has no GCC for ARM64 Windows, so
#   arm64 is built with Clang, which it compiles first (hours). "toolchain"
#   stops after that step, so CI can run it as a job of its own; a later "all"
#   on the same /work reuses it.
#
# Pinned sources:
#   shinchiro/mpv-winbuild-cmake (MIT): build system for mpv and its deps
#   zhongfly/mpv-winbuild (MIT): build.sh driver and compile-lgpl-libmpv.patch,
#     which builds mpv with -Dgpl=false and FFmpeg without GPL components
set -euo pipefail

WINBUILD_CMAKE_COMMIT=75033c1e5b207aee88d0c44a5839331ba64dfb5d
ZHONGFLY_COMMIT=4b2acbd735cb8ed6501fdcd910e152a84221163f

stage=${2:-all}
case "${1:-x86_64}" in
  x86_64) target=64; cpu=x86_64; compiler=gcc ;;
  arm64) target=aarch64; cpu=aarch64; compiler=clang ;;
  *) echo "unknown architecture: $1" >&2; exit 2 ;;
esac
case "$stage" in
  all) ;;
  toolchain) [ "$compiler" = clang ] || { echo "the toolchain stage is only for arm64" >&2; exit 2; } ;;
  *) echo "unknown stage: $stage" >&2; exit 2 ;;
esac
build=build$target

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
# OpenSSL is built here with Brotli/Zstandard/zlib certificate compression,
# which makes every static user of libcrypto link those libraries too. GNU ld
# needs them after libcrypto, and ngtcp2's OpenSSL QUIC check puts them first
# (upstream's clang/lld builds don't care about order). libmpv doesn't need
# TLS certificate compression, so build OpenSSL without it.
sed -i -e '/CONFIGURE_COMMAND/,$ {' -e 's/^\(\s*\)enable-brotli$/\1no-brotli/' \
  -e 's/^\(\s*\)enable-zstd$/\1no-zstd/' -e 's/^\(\s*\)\(enable-\)\?zlib$/\1no-zlib/' -e '}' \
  packages/openssl.cmake
if grep -q -E '^\s*(enable-)?(brotli|zstd|zlib)$' <(sed -n '/CONFIGURE_COMMAND/,$p' packages/openssl.cmake); then
  echo "OpenSSL compression options were not disabled" >&2; exit 1
fi

# zhongfly's build.sh skips the target runtimes when clang itself is already
# there, so build both here. The options must match the ones it passes.
if [ "$compiler" = clang ] && [ ! -e "$build/fehrust-toolchain-done" ]; then
  root=$PWD
  cmake -Wno-dev --fresh -DTARGET_ARCH=$cpu-w64-mingw32 -DCOMPILER_TOOLCHAIN=clang \
    -DCMAKE_INSTALL_PREFIX="$root/clang_root" \
    -DMINGW_INSTALL_PREFIX="$root/$build/install/$cpu-w64-mingw32" \
    -DCLANG_PACKAGES_LTO=ON -DENABLE_CCACHE=ON \
    -DSINGLE_SOURCE_LOCATION="$root/src_packages" -DRUSTUP_LOCATION="$root/install_rustup" \
    -G Ninja -H"$root" -B"$root/$build"
  ninja -C "$build" llvm
  ninja -C "$build" llvm-clang
  touch "$build/fehrust-toolchain-done"
fi
if [ "$stage" = toolchain ]; then echo "Done: Clang toolchain for $cpu"; exit 0; fi

rm -f release/mpv-dev*"$cpu"*.7z
bash ../zhongfly/build.sh -t "$target" -c "$compiler" -s true

dev=$(ls release/mpv-dev*"$cpu"*.7z | head -1)
rm -rf /tmp/dev && mkdir -p /tmp/dev && 7z x -o/tmp/dev "$dev" >/dev/null
mkdir -p /out
cp /tmp/dev/libmpv-2.dll "$dev" /out/
# Evidence that the build is LGPL: mpv's and FFmpeg's own configuration.
grep -h -i -E "gpl|license" "$build"/mpv-*/meson-logs/meson-log.txt 2>/dev/null | head -50 > /out/mpv-license-config.txt || true
cp "$build"/packages/ffmpeg-prefix/src/ffmpeg-build/ffbuild/config.log /out/ffmpeg-config.log 2>/dev/null || true
(cd /out && sha256sum libmpv-2.dll > libmpv-2.dll.sha256)
echo "Done: /out/libmpv-2.dll"
