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

# Licence files of every bundled library, copied from its source tree into
# /out/licenses/<package>/ and packed as libmpv-licenses.zip (shipped by
# release.yml in a licenses/ folder next to the DLL).
rm -rf /out/licenses
mkdir -p /out/licenses
for pkgdir in src_packages/*/; do
  pkg=$(basename "$pkgdir")
  found=0
  while IFS= read -r f; do
    mkdir -p "/out/licenses/$pkg"
    cp "$f" "/out/licenses/$pkg/" && found=1
  done < <(find "$pkgdir" -maxdepth 2 -type f \( -iname 'COPYING*' -o -iname 'LICENSE*' \
             -o -iname 'LICENCE*' -o -iname 'NOTICE*' -o -iname 'AUTHORS*' -o -iname 'FTL.TXT' \
             -o -iname 'LICENSE.TXT' \) ! -path '*/.git/*' 2>/dev/null)
  # FreeType keeps its licences under docs/.
  for f in "$pkgdir"docs/FTL.TXT "$pkgdir"docs/LICENSE.TXT "$pkgdir"docs/GPLv2.TXT; do
    [ -f "$f" ] && { mkdir -p "/out/licenses/$pkg"; cp "$f" "/out/licenses/$pkg/"; found=1; }
  done
  [ "$found" = 1 ] || echo "collect-evidence: warning: no licence file found for $pkg" >&2
done
# mpv and FFmpeg must be covered even if their trees live outside src_packages.
for pair in "mpv:$mpvsrc" "ffmpeg:$ffsrc"; do
  name=${pair%%:*}; dir=${pair#*:}
  mkdir -p "/out/licenses/$name"
  find "$dir" -maxdepth 1 -type f \( -iname 'COPYING*' -o -iname 'LICENSE*' -o -iname 'Copyright' \) \
    -exec cp {} "/out/licenses/$name/" \;
  ls /out/licenses/"$name"/* >/dev/null 2>&1 || fail "no licence files collected for $name"
done
(cd /out && rm -f libmpv-licenses.zip && python3 -m zipfile -c libmpv-licenses.zip licenses/) \
  || fail "cannot create libmpv-licenses.zip"
sha256sum /out/libmpv-licenses.zip | cut -d' ' -f1 > /out/libmpv-licenses.zip.sha256
echo "licence files collected for: $(ls /out/licenses | tr '\n' ' ')"
