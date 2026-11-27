#!/bin/sh
# Build the web client: the wasm32 release build, wasm-bindgen's JavaScript for it, and
# the static files, into one directory that the server serves as OPENWORKPLACE_WEB_DIR.
#
#   scripts/build-web.sh [DIR]    DIR defaults to web-dist in cargo's target directory
#
# Needs the wasm32-unknown-unknown target and the wasm-bindgen command of the version in
# Cargo.lock. Downloads nothing but what cargo needs. POSIX sh, for the Alpine build.
set -eu
here=$(pwd)
cd "$(dirname "$0")/.."

version=$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/version = |"/, ""); print; exit }' Cargo.lock)
have=$(wasm-bindgen --version 2>/dev/null | awk '{print $2}' || true)
if [ "$have" != "$version" ]; then
  echo "build-web: needs wasm-bindgen $version (found '${have:-none}'):" >&2
  echo "  cargo install wasm-bindgen-cli --version $version --locked" >&2
  exit 1
fi

target=$(cargo metadata --locked --format-version 1 --no-deps |
  sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
case "${1:-}" in
  "") out="$target/web-dist" ;;
  /*) out=$1 ;;
  *) out="$here/$1" ;;
esac

# Small before fast: the module is downloaded. Only this build is affected.
CARGO_PROFILE_RELEASE_OPT_LEVEL=s \
CARGO_PROFILE_RELEASE_LTO=true \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
CARGO_PROFILE_RELEASE_STRIP=true \
  cargo build --locked --release --target wasm32-unknown-unknown -p openworkplace-web

mkdir -p "$out"
# What an earlier build left; nothing else in the directory is touched.
rm -rf "$out/snippets" "$out/openworkplace_web.js" "$out/openworkplace_web_bg.wasm"
wasm-bindgen --target web --no-typescript --out-dir "$out" \
  "$target/wasm32-unknown-unknown/release/openworkplace_web.wasm"
cp crates/openworkplace-web/assets/* "$out/"

size=$(wc -c <"$out/openworkplace_web_bg.wasm" | tr -d ' ')
packed=$(gzip -9 -c "$out/openworkplace_web_bg.wasm" | wc -c | tr -d ' ')
echo "build-web: $out (wasm $size bytes, $packed gzipped)"
