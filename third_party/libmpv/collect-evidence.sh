#!/bin/bash
# Run inside the build container after build.sh (same /work volume, /out mount).
# Collects licence evidence and component versions into /out.
set -uo pipefail
fail() { echo "collect-evidence: $*" >&2; exit 1; }

cd /work/mpv-winbuild-cmake || fail "/work/mpv-winbuild-cmake not found (did build.sh run?)"
mkdir -p /out

mpvlog=$(find build64 -name meson-log.txt -path '*mpv*' 2>/dev/null | head -1)
[ -n "$mpvlog" ] || fail "mpv meson-log.txt not found under build64"
fflog=$(find build64 -name config.log -path '*ffmpeg*' 2>/dev/null | head -1)
[ -n "$fflog" ] || fail "FFmpeg ffbuild/config.log not found under build64"

grep -h -i -E "gpl|license" "$mpvlog" | head -50 > /out/mpv-license-config.txt
[ -s /out/mpv-license-config.txt ] || fail "no gpl/license lines in $mpvlog"
cp "$fflog" /out/ffmpeg-config.log

# Source tree of a package: a git checkout under src_packages or the build dir.
srcdir() {
  find src_packages build64 -maxdepth 3 -type d -name "$1" 2>/dev/null |
    while read -r d; do [ -e "$d/.git" ] && { echo "$d"; break; }; done
}
version_of() { # dir, fallback file
  local v
  v=$(git -C "$1" describe --tags --always 2>/dev/null) || v=""
  [ -n "$v" ] || v=$(cat "$1/$2" 2>/dev/null | head -1)
  echo "${v:-unknown}"
}
mpvsrc=$(srcdir mpv); ffsrc=$(srcdir ffmpeg)
[ -n "$mpvsrc" ] || fail "mpv git source dir not found"
[ -n "$ffsrc" ] || fail "ffmpeg git source dir not found"
{
  echo "mpv_version=$(version_of "$mpvsrc" VERSION)"
  echo "mpv_revision=$(git -C "$mpvsrc" rev-parse HEAD)"
  echo "mpv_source=$(git -C "$mpvsrc" remote get-url origin 2>/dev/null)"
  echo "ffmpeg_version=$(version_of "$ffsrc" RELEASE)"
  echo "ffmpeg_revision=$(git -C "$ffsrc" rev-parse HEAD)"
  echo "ffmpeg_source=$(git -C "$ffsrc" remote get-url origin 2>/dev/null)"
} > /out/versions.txt
cat /out/versions.txt
