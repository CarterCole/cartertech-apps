#!/usr/bin/env bash
# Everything a change must pass. Database tests run when OPENWORKPLACE_TEST_DATABASE_URL is set
# (scripts/test-db.sh start, then export OPENWORKPLACE_TEST_DATABASE_URL=$(scripts/test-db.sh url)).
set -euo pipefail
cd "$(dirname "$0")/.."
# The vendored PDF.js is as scripts/vendor-pdfjs.sh wrote it.
scripts/vendor-pdfjs.sh --check
if command -v node >/dev/null; then
  node --check crates/openworkplace-web/pdf/frame.js
  node --check crates/openworkplace-web/js/pdf-host.js
fi
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# The server again with the Kith hub in it: sign-in, the mail API and their tests.
cargo clippy --workspace --all-targets --features openworkplace-server/embedded-hub -- -D warnings
cargo test -p openworkplace-server --features embedded-hub
cargo check --target wasm32-unknown-unknown -p openworkplace-types -p openworkplace-sanitizer
# The web client's user interface exists only on wasm32.
cargo clippy --target wasm32-unknown-unknown -p openworkplace-web -- -D warnings
# The end-to-end test needs Docker for its throwaway Postgres.
if docker info >/dev/null 2>&1; then
  scripts/smoke.sh
  # The web client in a real browser, when there is one.
  chrome=${CHROME:-"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"}
  if [ -x "$chrome" ] && command -v node >/dev/null; then
    scripts/web-smoke.mjs
  else
    echo "skipped scripts/web-smoke.mjs: Google Chrome or Node is not available" >&2
  fi
else
  echo "skipped scripts/smoke.sh and scripts/web-smoke.mjs: Docker is not available" >&2
fi
