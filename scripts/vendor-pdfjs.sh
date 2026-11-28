#!/bin/sh
# The vendored PDF.js (crates/openworkplace-web/vendor/pdfjs), derived from the one
# published tarball this script names. It downloads nothing and runs nothing from it.
#
#   scripts/vendor-pdfjs.sh TARBALL           verify TARBALL and write the vendored files
#   scripts/vendor-pdfjs.sh --check TARBALL   verify TARBALL and compare, writing nothing
#   scripts/vendor-pdfjs.sh --check           compare the vendored files with SHA256SUMS
#
# To take another version, change VERSION and INTEGRITY (the registry's `dist.integrity`),
# run this, and update the README in the vendored directory.
set -eu
here=$(pwd)
cd "$(dirname "$0")/.."

VERSION=6.5.438
INTEGRITY=sha512-vg8Pw1x+AFKy4AMDvhuWl5cOYV8d698UoEANoFFhc79hqXDnZQqnOXoxw3HG907WHOg1JYOvLhP756boddFxpA==
DEST=crates/openworkplace-web/vendor/pdfjs
export LC_ALL=C

sums() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

# Every file of the directory but the two this repository writes itself, in one order.
listing() {
  (cd "$1" && find . ! -type d ! -path ./README.md ! -path ./SHA256SUMS | sed 's|^\./||' | sort)
}

# The sums of a directory, as SHA256SUMS holds them.
summed() {
  listing "$1" | (cd "$1" && while IFS= read -r file; do sums "$file"; done)
}

usage() {
  echo "usage: $0 TARBALL | --check [TARBALL]" >&2
  exit 2
}

check=
if [ "${1:-}" = --check ]; then
  check=yes
  shift
fi
[ $# -le 1 ] || usage

if [ $# -eq 0 ]; then
  [ -n "$check" ] || usage
  if ! summed "$DEST" | cmp -s - "$DEST/SHA256SUMS"; then
    echo "vendor-pdfjs: $DEST differs from its SHA256SUMS" >&2
    exit 1
  fi
  echo "vendor-pdfjs: $DEST matches its SHA256SUMS"
  exit 0
fi

case "$1" in /*) tarball=$1 ;; *) tarball="$here/$1" ;; esac
got="sha512-$(openssl dgst -sha512 -binary "$tarball" | openssl base64 -A)"
if [ "$got" != "$INTEGRITY" ]; then
  echo "vendor-pdfjs: $tarball is not pdfjs-dist $VERSION: its integrity is $got" >&2
  exit 1
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/vendor-pdfjs.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$work/package-root" "$work/out"
tar -xzf "$tarball" -C "$work/package-root"
from="$work/package-root/package"
out="$work/out"

# Copy these, relative to $2 in the package, into directory $1 of the output.
take() {
  to="$out/$1"
  at="$from/$2"
  shift 2
  mkdir -p "$to"
  for file in "$@"; do
    if [ ! -f "$at/$file" ] || [ -L "$at/$file" ]; then
      echo "vendor-pdfjs: the package has no file $at/$file" >&2
      exit 1
    fi
    cp "$at/$file" "$to/$file"
    chmod 644 "$to/$file"
  done
}

take . . LICENSE
# The library, its parsing worker and its drawing worker. The "legacy" build, which
# brings its own polyfills for older browsers. Not the scripting sandbox, the viewer,
# or source maps.
take . legacy/build pdf.min.mjs pdf.worker.min.mjs pdf.renderer.min.mjs
# JBIG2 and JPEG 2000 images, decoded in JavaScript: the frame's policy allows no
# WebAssembly. QuickJS, which runs a PDF's scripts, is not taken.
take wasm wasm jbig2_nowasm_fallback.js openjpeg_nowasm_fallback.js \
  LICENSE_JBIG2 LICENSE_PDFJS_JBIG2 LICENSE_OPENJPEG LICENSE_PDFJS_OPENJPEG
# The standard 14 fonts, for PDFs that leave them out.
take standard_fonts standard_fonts LICENSE_FOXIT LICENSE_LIBERATION \
  FoxitDingbats.pfb FoxitFixed.pfb FoxitFixedBold.pfb FoxitFixedBoldItalic.pfb \
  FoxitFixedItalic.pfb FoxitSerif.pfb FoxitSerifBold.pfb FoxitSerifBoldItalic.pfb \
  FoxitSerifItalic.pfb FoxitSymbol.pfb LiberationSans-Bold.ttf \
  LiberationSans-BoldItalic.ttf LiberationSans-Italic.ttf LiberationSans-Regular.ttf
# Character maps, for CJK text in fonts a PDF leaves out.
# shellcheck disable=SC2046 # the names have no spaces
take cmaps cmaps LICENSE $(cd "$from/cmaps" && ls | grep '^[A-Za-z0-9-]*\.bcmap$')

summed "$out" >"$work/SHA256SUMS"

if [ -n "$check" ]; then
  cp "$work/SHA256SUMS" "$out/SHA256SUMS"
  if ! diff -r -x README.md "$out" "$DEST"; then
    echo "vendor-pdfjs: $DEST is not what the tarball gives" >&2
    exit 1
  fi
  echo "vendor-pdfjs: $DEST is what the tarball gives"
  exit 0
fi

mkdir -p "$DEST"
# Everything but the README is replaced.
find "$DEST" -mindepth 1 -maxdepth 1 ! -name README.md -exec rm -rf {} +
cp -R "$out/." "$DEST/"
cp "$work/SHA256SUMS" "$DEST/SHA256SUMS"
echo "vendor-pdfjs: wrote $DEST ($(listing "$DEST" | wc -l | tr -d ' ') files, pdfjs-dist $VERSION)"
