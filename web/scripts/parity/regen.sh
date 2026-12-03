#!/usr/bin/env bash
# Regenerate src/math/__fixtures__/rust-golden.json from the real Rust crate.
# Run from anywhere: ./web/scripts/parity/regen.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$here/target}"
cargo build --release -q --manifest-path "$here/Cargo.toml"
node "$here/gen.mjs" | "$CARGO_TARGET_DIR/release/parity" > "$here/../../src/math/__fixtures__/rust-golden.json"
echo "wrote web/src/math/__fixtures__/rust-golden.json"
