#!/usr/bin/env bash
# Everything a change must pass. Database tests run when OPENWORKPLACE_TEST_DATABASE_URL is set
# (scripts/test-db.sh start, then export OPENWORKPLACE_TEST_DATABASE_URL=$(scripts/test-db.sh url)).
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# The server again with the Kith hub in it: sign-in, the mail API and their tests.
cargo clippy --workspace --all-targets --features openworkplace-server/embedded-hub -- -D warnings
cargo test -p openworkplace-server --features embedded-hub
cargo check --target wasm32-unknown-unknown -p openworkplace-types -p openworkplace-sanitizer
# The end-to-end test needs Docker for its throwaway Postgres.
if docker info >/dev/null 2>&1; then
  scripts/smoke.sh
else
  echo "skipped scripts/smoke.sh: Docker is not available" >&2
fi
