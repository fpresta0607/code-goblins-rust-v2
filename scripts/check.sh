#!/bin/sh
set -eu

GOBLINS_ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$GOBLINS_ROOT"

PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s scripts -p 'test_dispatch_policy.py'
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
npm --prefix apps/web test
npm --prefix apps/web run build
