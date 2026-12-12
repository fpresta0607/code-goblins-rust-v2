#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
source=crates/goblins-core/src/browser/install.rs
version=$(sed -n 's/^ *version: "\([0-9.]*\)",$/\1/p' "$source")
digest=$(sed -n 's/^ *archive_sha256: "\([a-f0-9]\{64\}\)",$/\1/p' "$source")
test -n "$version" && test -n "$digest" || exit 1
mkdir -p target
archive="target/chrome-headless-shell-$version.zip"
if [ ! -f "$archive" ]; then
    curl --fail --silent --show-error --max-time 240 -o "$archive.part" \
        "https://storage.googleapis.com/chrome-for-testing-public/$version/linux64/chrome-headless-shell-linux64.zip"
    printf '%s  %s\n' "$digest" "$archive.part" | sha256sum --check
    mv "$archive.part" "$archive"
fi
printf '%s  %s\n' "$digest" "$archive" | sha256sum --check
