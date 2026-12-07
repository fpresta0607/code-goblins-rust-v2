#!/bin/sh
# Source qualification and explicit publication of a development revision.
# This never tags or publishes a production release, nor bypasses branch rules.
set -eu
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
case "${1:-}" in
  --check-only) PUBLISH=no ;;
  --publish) PUBLISH=yes ;;
  *) echo "Usage: $0 --check-only | --publish" >&2; exit 2 ;;
esac
[ "$#" -eq 1 ] || exit 2
[ -z "$(git status --porcelain --untracked-files=normal)" ] || { echo 'Commit reviewed source changes before qualification.' >&2; exit 2; }
COMMIT=$(git rev-parse HEAD)
if [ "$PUBLISH" = yes ]; then
  DEST=$(git remote get-url --push --all origin)
  case "$DEST" in
    https://github.com/fpresta0607/code-goblins-rust-v2.git|git@github.com:fpresta0607/code-goblins-rust-v2.git|ssh://git@github.com/fpresta0607/code-goblins-rust-v2.git) ;;
    *) echo 'Refusing publication: origin must point only to the standalone V2 repository.' >&2; exit 2 ;;
  esac
fi
for tool in cargo rustc npm node python3 git; do
  command -v "$tool" >/dev/null || { echo "Missing required tool: $tool" >&2; exit 2; }
done
printf 'Qualifying source commit %s\n' "$COMMIT"
npm --prefix apps/web ci --include=dev
sh scripts/check.sh
(cd apps/web && npx --no-install playwright install chromium && npm run test:browser)
cargo build --locked --release
./target/release/goblinsd --version
./target/release/goblinsd --help >/dev/null
[ "$(git rev-parse HEAD)" = "$COMMIT" ] && [ -z "$(git status --porcelain --untracked-files=normal)" ] || { echo 'Source changed during qualification. Refusing publication.' >&2; exit 1; }
printf 'Source and fixture checks passed for %s. Live release gates remain separate.\n' "$COMMIT"
if [ "$PUBLISH" = no ]; then exit 0; fi
# Atomic, exact-SHA, no forced updates. If an ambiguous response occurs,
# examine ls-remote before retrying; the script does not retry a write.
if ! git push --atomic origin "$COMMIT:refs/heads/main" "$COMMIT:refs/heads/development/v2-rust"; then
  echo 'Push rejected or outcome uncertain. Inspect git ls-remote origin before retrying.' >&2
  exit 1
fi
REFS=$(git ls-remote --refs origin refs/heads/main refs/heads/development/v2-rust)
for REF in refs/heads/main refs/heads/development/v2-rust; do
  ACTUAL=$(printf '%s\n' "$REFS" | awk -v ref="$REF" '$2==ref {print $1}')
  [ "$ACTUAL" = "$COMMIT" ] || { echo "Remote ref $REF did not match the candidate; inspect remote before taking any action." >&2; exit 1; }
done
printf 'Verified main and development/v2-rust at %s. No production release tag created.\n' "$COMMIT"
