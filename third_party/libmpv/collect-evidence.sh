#!/bin/bash
# Run inside the build container after build.sh (same /work volume, /out mount).
# Collects licence evidence and component versions into /out.
# Usage: collect-evidence.sh [x86_64|arm64], the architecture given to build.sh.
set -uo pipefail
fail() { echo "collect-evidence: $*" >&2; exit 1; }
# The compiler decides which runtime libraries are linked in statically.
case "${1:-x86_64}" in
  x86_64) build=build64; runtime=gcc ;;
  arm64) build=buildaarch64; runtime=llvm ;;
  *) fail "unknown architecture: $1" ;;
esac

cd /work/mpv-winbuild-cmake || fail "/work/mpv-winbuild-cmake not found (did build.sh run?)"
mkdir -p /out

# The build deletes each package's build directory after installing it, so
# meson-log.txt and ffbuild/config.log are gone. ExternalProject keeps each
# step's output in the package's stamp directory; use those.
stamps=$build/packages
mpvlog=$stamps/mpv-prefix/src/mpv-stamp/mpv-configure-out.log
[ -s "$mpvlog" ] || fail "mpv configure log not found: $mpvlog"
fflog=$stamps/ffmpeg-prefix/src/ffmpeg-stamp/ffmpeg-configure-out.log
[ -s "$fflog" ] || fail "FFmpeg configure log not found: $fflog"

grep -h -i -E "gpl|license" "$mpvlog" | head -50 > /out/mpv-license-config.txt
[ -s /out/mpv-license-config.txt ] || fail "no gpl/license lines in $mpvlog"
# FFmpeg's configure output (ends with its "License:" line) plus the exact
# configure command line, so --enable-gpl would be visible.
{
  cat "$fflog"
  echo "---- configure command ----"
  cat "$stamps/ffmpeg-prefix/src/ffmpeg-stamp/ffmpeg-configure-.cmake"
} > /out/ffmpeg-config.log
grep -q "^License: LGPL" /out/ffmpeg-config.log || fail "FFmpeg configure output does not report an LGPL licence"

# Source tree of a package: a git checkout under src_packages or the build dir.
srcdir() {
  find src_packages "$build" -maxdepth 3 -type d -name "$1" 2>/dev/null |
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

# Packages linked into libmpv-2.dll: mpv and everything it depends on,
# following the DEPENDS lists in packages/*.cmake, plus the MinGW-w64 and
# compiler (GCC, or LLVM's compiler-rt, libunwind and libc++) runtimes that are
# linked statically.
deps_of() {
  local tok var
  awk '/DEPENDS/{f=1} f{print} f&&/\)/{exit}' "packages/$1.cmake" 2>/dev/null |
    sed 's/DEPENDS//;s/[()]//g' | tr -s ' \t' '\n' |
    while read -r tok; do
      if [[ $tok =~ ^\$\{([A-Za-z0-9_]+)\}$ ]]; then
        # Optional dependency set elsewhere, e.g. set(ffmpeg_uavs3d "uavs3d").
        var=${BASH_REMATCH[1]}
        grep -rhoE "set\($var +\"?[a-z0-9_.+-]+\"?\)" cmake packages CMakeLists.txt 2>/dev/null |
          sed -E 's/.* +"?([^")]+)"?\)/\1/' | sort -u
      elif [[ $tok =~ ^[a-z0-9_.+-]+$ ]]; then
        echo "$tok"
      fi
    done
}
declare -A seen
queue=(mpv)
while [ ${#queue[@]} -gt 0 ]; do
  p=${queue[0]}; queue=("${queue[@]:1}")
  [ -n "${seen[$p]:-}" ] && continue
  # Some optional dependencies are not built for every architecture.
  [ -e "$stamps/$p-prefix/src/$p-stamp/$p-done" ] || { echo "not built, so not linked: $p"; continue; }
  seen[$p]=1
  for d in $(deps_of "$p"); do [ -f "packages/$d.cmake" ] && queue+=("$d"); done
done
[ -n "${seen[ffmpeg]:-}" ] || fail "dependency walk from mpv did not reach ffmpeg"
# Every external library FFmpeg was configured with must be in the walk.
for lib in $(grep -oE -- '--enable-lib[a-z0-9_]+' "$stamps/ffmpeg-prefix/src/ffmpeg-stamp/ffmpeg-configure-.cmake" | sed 's/--enable-lib//' | sort -u); do
  case "$lib" in freetype) cand=freetype2 ;; mp3lame) cand=lame ;; *) cand=$lib ;; esac
  [ -n "${seen[$cand]:-}" ] || [ -n "${seen[lib$cand]:-}" ] ||
    fail "FFmpeg links lib$lib but the dependency walk has no package for it"
done
linked=$( (printf '%s\n' "${!seen[@]}"; echo mingw-w64; echo "$runtime") | sort -u)
echo "$linked" > /out/linked-packages.txt
echo "linked packages: $(echo "$linked" | wc -l)"

pkgsrc() { # source dir of a package (src_packages/<pkg>, else its git checkout)
  if [ -d "src_packages/$1" ]; then echo "src_packages/$1"; else srcdir "$1"; fi
}

# Exact source of every linked package: git revision, or the archive URL and
# hash from its .cmake file.
{
  for pkg in $linked; do
    dir=$(pkgsrc "$pkg")
    if [ -n "$dir" ] && [ -e "$dir/.git" ]; then
      echo "$pkg git $(git -C "$dir" remote get-url origin 2>/dev/null) $(git -C "$dir" rev-parse HEAD)"
    else
      url=$(grep -m1 -oE 'URL +[^ ]+' "packages/$pkg.cmake" 2>/dev/null | awk '{print $2}')
      hash=$(grep -m1 -oE 'URL_HASH +[^ ]+' "packages/$pkg.cmake" 2>/dev/null | awk '{print $2}')
      echo "$pkg archive ${url:-unknown} ${hash:-}"
    fi
  done
} > /out/package-revisions.txt
grep -q " unknown" /out/package-revisions.txt && echo "collect-evidence: note: some sources have no recorded URL (see package-revisions.txt; the source archive has them)" >&2

# Corresponding source: the linked packages' source trees (without .git), the
# build recipes, and the patches applied by build.sh, as one archive.
srclist=()
for pkg in $linked; do
  dir=$(pkgsrc "$pkg")
  [ -n "$dir" ] && [ -d "$dir" ] || fail "no source tree for linked package $pkg"
  if [ "$pkg" = llvm ]; then
    # Only the runtimes end up in the DLL, not the compiler.
    for part in LICENSE.TXT cmake compiler-rt libcxx libcxxabi libunwind llvm/cmake openmp runtimes; do
      [ -e "$dir/$part" ] || fail "LLVM source has no $part"
      srclist+=("$dir/$part")
    done
  else
    srclist+=("$dir")
  fi
done
# The whole (patched) mpv-winbuild-cmake build system: CMakeLists.txt, the
# *.in templates it configures, cmake/, packages/, toolchain/ and scripts.
buildsys=()
for entry in * .[!.]*; do
  case "$entry" in .git|build64|buildaarch64|clang_root|src_packages|'.[!.]*') ;; *) [ -e "$entry" ] && buildsys+=("$entry") ;; esac
done
tar --exclude=.git -cf - "${srclist[@]}" "${buildsys[@]}" \
  /out/package-revisions.txt 2>/dev/null | xz -T0 -6 > /out/libmpv-source.tar.xz \
  || fail "cannot create libmpv-source.tar.xz"
sha256sum /out/libmpv-source.tar.xz | cut -d' ' -f1 > /out/libmpv-source.tar.xz.sha256
ls -l /out/libmpv-source.tar.xz

# Licence files of every linked package -> /out/licenses/<package>/, packed as
# libmpv-licenses.zip (shipped by release.yml in a licenses/ folder next to
# the DLL). A linked package without a licence file fails the build.
rm -rf /out/licenses
mkdir -p /out/licenses
missing=()
for pkg in $linked; do
  dir=$(pkgsrc "$pkg"); dest=/out/licenses/$pkg
  mkdir -p "$dest"
  find "$dir/" -maxdepth 2 -type f \( -iname 'COPYING*' -o -iname 'LICENSE*' -o -iname 'LICENCE*' \
         -o -iname 'COPYRIGHT*' -o -iname 'NOTICE*' -o -iname 'FTL.TXT' \) \
       ! -path '*/.git/*' -printf '%P\n' 2>/dev/null |
    while read -r f; do mkdir -p "$dest/$(dirname "$f")"; cp "$dir/$f" "$dest/$f"; done
  case "$pkg" in
    # Header-only packages carry their licence in the header comment.
    nvcodec-headers) sed -n '1,/\*\//p' "$dir/include/ffnvcodec/dynlink_cuda.h" > "$dest/LICENSE-from-header.txt" ;;
    vapoursynth) sed -n '1,/\*\//p' "$dir/include/VapourSynth4.h" > "$dest/LICENSE-from-header.txt" ;;
    # Opus model data, distributed under the Opus licence.
    opus-dnn) cp "$(pkgsrc opus)"/COPYING "$dest/COPYING" ;;
    # Sparse checkouts: the licence file is in git but not checked out.
    angle-headers) git -C "$dir" show HEAD:LICENSE > "$dest/LICENSE" ;;
    amf-headers) git -C "$dir" show HEAD:LICENSE.txt > "$dest/LICENSE.txt" ;;
    # GCC source is a tarball; take the runtime library exception and its licence.
    gcc) tar -xJf "$dir"/gcc-*.tar.xz -C "$dest" --strip-components=1 --no-wildcards-match-slash --wildcards \
           '*/COPYING.RUNTIME' '*/COPYING3' '*/COPYING3.LIB' 2>/dev/null ;;
  esac
  # Packages fetched as a tarball: take the licence files from its top level.
  if ! ls "$dest"/* >/dev/null 2>&1; then
    for t in "$dir"/*.tar.*; do
      [ -f "$t" ] && tar -xf "$t" -C "$dest" --strip-components=1 --no-wildcards-match-slash \
        --wildcards '*/COPYING*' '*/LICENSE*' '*/LICENCE*' '*/COPYRIGHT*' 2>/dev/null
    done
  fi
  find "$dest" -type f -empty -delete
  ls "$dest"/* >/dev/null 2>&1 || missing+=("$pkg")
done
[ ${#missing[@]} -eq 0 ] || fail "no licence file for linked package(s): ${missing[*]}"
(cd /out && rm -f libmpv-licenses.zip && python3 -m zipfile -c libmpv-licenses.zip licenses/) \
  || fail "cannot create libmpv-licenses.zip"
sha256sum /out/libmpv-licenses.zip | cut -d' ' -f1 > /out/libmpv-licenses.zip.sha256
echo "licence files collected for: $(ls /out/licenses | tr '\n' ' ')"
