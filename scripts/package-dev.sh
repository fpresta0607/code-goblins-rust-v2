#!/bin/sh
# Build a checked development artifact from an exact, clean source revision.
# This does not certify real providers, native installers, or a full V2 release.
set -eu
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
[ "$#" -eq 1 ] || { echo "usage: $0 /absolute/output-directory" >&2; exit 2; }
case "$1" in /*) ;; *) echo 'output directory must be absolute' >&2; exit 2 ;; esac
mkdir -p "$1"
OUT=$(CDPATH='' cd -- "$1" && pwd)
case "$OUT/" in "$ROOT/"*) echo 'output must be outside the checkout' >&2; exit 2 ;; esac
[ -z "$(git status --porcelain --untracked-files=normal)" ] || { echo 'commit source changes before packaging' >&2; exit 2; }
for tool in cargo npm node python3 git; do command -v "$tool" >/dev/null || { echo "missing build tool: $tool" >&2; exit 2; }; done
COMMIT=$(git rev-parse HEAD)
NAME="code-goblins-v2-dev-$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)-$(git rev-parse --short=12 HEAD)"
[ ! -e "$OUT/$NAME.tar.gz" ] || { echo 'package already exists; choose an empty output directory' >&2; exit 2; }
# An isolated checkout prevents untracked state or stale build products from
# leaking into the package or influencing the verification result.
TEMP=$(mktemp -d "${TMPDIR:-/tmp}/goblins-package.XXXXXXXX")
STAGED=
cleanup() {
  [ -z "$STAGED" ] || rm -f "$STAGED"
  git -C "$ROOT" worktree remove --force "$TEMP/source" >/dev/null 2>&1 || true
  rm -rf "$TEMP"
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
git worktree add --detach "$TEMP/source" "$COMMIT"
cd "$TEMP/source"
npm --prefix apps/web ci --include=dev
sh scripts/check.sh
cargo build --locked --release
./target/release/goblinsd --version
./target/release/goblinsd --help >/dev/null
[ "$(git rev-parse HEAD)" = "$COMMIT" ]
[ -z "$(git status --porcelain --untracked-files=normal)" ] || { echo 'build changed tracked or unignored source' >&2; exit 1; }
# Whitelist runtime files. Do not copy the checkout, node_modules, target,
# runtime state, credential references or provider profiles into the archive.
mkdir -p "$TEMP/$NAME/bin" "$TEMP/$NAME/web" "$TEMP/$NAME/docs" "$TEMP/$NAME/deploy"
cp target/release/goblinsd "$TEMP/$NAME/bin/"
cp -R apps/web/dist/. "$TEMP/$NAME/web/"
cp docs/*.md "$TEMP/$NAME/docs/"
cp deploy/systemd/goblinsd.service "$TEMP/$NAME/deploy/"
cp README.md LICENSE "$TEMP/$NAME/"
cp apps/web/NOTICE.md "$TEMP/$NAME/docs/web-NOTICE.md"
cp apps/web/LICENSE.code-goblins "$TEMP/$NAME/docs/LICENSE.code-goblins"
cp apps/web/src/assets/pixelify-sans-OFL.txt "$TEMP/$NAME/docs/pixelify-sans-OFL.txt"
cp apps/web/src/assets/nunito-OFL.txt apps/web/src/assets/jetbrains-mono-OFL.txt "$TEMP/$NAME/docs/"
mkdir -p "$TEMP/$NAME/docs/design-system"
cp docs/design-system/README.md "$TEMP/$NAME/docs/design-system/"
printf '%s\n' "$COMMIT" > "$TEMP/$NAME/SOURCE_COMMIT"
printf '%s\n' 'DEVELOPMENT ARTIFACT: locked Rust and web source checks passed; live provider, installed Herdr, native platform, remote worker and mobile pairing qualification not implied.' > "$TEMP/$NAME/QUALIFICATION.txt"
python3 - "$TEMP/$NAME" "$TEMP/$NAME.tar.gz" <<'PY'
import hashlib, pathlib, sys, tarfile
root, archive = map(pathlib.Path, sys.argv[1:])
files = []
for path in sorted(root.rglob('*')):
    if path.is_symlink() or not (path.is_dir() or path.is_file()):
        raise SystemExit(f'Unexpected package entry: {path}')
    if path.is_file():
        relative = path.relative_to(root).as_posix()
        if '\n' in relative or '\r' in relative:
            raise SystemExit('Unexpected newline in package entry')
        files.append(f'{hashlib.sha256(path.read_bytes()).hexdigest()}  {relative}')
(root / 'SHA256SUMS').write_text('\n'.join(files) + '\n', encoding='utf-8')
with tarfile.open(archive, 'w:gz') as tar:
    tar.add(root, arcname=root.name)
PY
# No overwrite even if another packaging process has reached this point.
# A hard link is not portable across output filesystems, so stage beside the
# destination and then publish using a no-clobber hard link.
STAGED=$(mktemp "$OUT/.goblins-package.XXXXXXXX")
cp "$TEMP/$NAME.tar.gz" "$STAGED"
if ! ln "$STAGED" "$OUT/$NAME.tar.gz"; then rm -f "$STAGED"; exit 1; fi
rm -f "$STAGED"
STAGED=
printf 'Development archive: %s\n' "$OUT/$NAME.tar.gz"
