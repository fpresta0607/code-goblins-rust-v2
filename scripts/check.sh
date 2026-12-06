#!/bin/sh
set -eu

GOBLINS_ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$GOBLINS_ROOT"

cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
npm --prefix apps/web test
npm --prefix apps/web run build
