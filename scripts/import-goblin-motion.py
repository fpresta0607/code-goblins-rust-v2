#!/usr/bin/env python3
"""Reuse the exact V1 sprite sheets without a runtime dependency on V1.

Usage: python3 scripts/import-goblin-motion.py /path/to/original/code-goblins
The commit must exist in the donor checkout. No remote request is made.
"""
import hashlib
import pathlib
import subprocess
import sys

REVISION = "c6c3449e321b7509906d52c9c83b48bb6b7c21e8"
ASSETS = {
    "goblin-ceo-working-96.webp": "0368c23263e93ab9c51e4ed8a01c1b129232855a",
    "goblin-ceo-demon-96.webp": "b34c9c90aa512da440b38dfab219e52918e630ad",
    "goblin-ceo-states-96.webp": "a5ae81d09fc251b657d2da6433ed16b960ba8829",
    "goblin-builder-working-80.webp": "e136b24a30612e1d36e55e63a4a622f7fcaad467",
    "goblin-builder-demon-80.webp": "c694fa70e1482396514c8e4526d156a7a27f272e",
    "goblin-reviewer-working-80.webp": "352ab8fd60f8acd573d89b22d70e19f6959daa69",
    "goblin-reviewer-demon-80.webp": "579638d63e43b6226f8a4e406063ad75f62c97b2",
    "goblin-tester-working-80.webp": "b57949b172af0d6f453f682479156f6081618641",
    "goblin-tester-demon-80.webp": "bbfd8791d94122bc472e5f8a2199ffc5a822664b",
    "goblin-builder-still-80.webp": "bf8d82b6bf0b9da81acd5fdd52d7d5c6bd8c94a3",
    "goblin-reviewer-still-80.webp": "c845336aba99bc7fd38cfb8040abaade452fcc37",
    "goblin-tester-still-80.webp": "96f40bf99c38c1e21c48a4f4d0d5dc17d62ff0da",
}

def main() -> None:
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    donor = pathlib.Path(sys.argv[1]).resolve(strict=True)
    dest = pathlib.Path(__file__).resolve().parents[1] / "apps/web/src/assets/motion"
    captured = {}
    for name, expected in ASSETS.items():
        data = subprocess.check_output(["git", "-C", str(donor), "show", f"{REVISION}:frontend/public/assets/{name}"])
        digest = hashlib.sha1(b"blob " + str(len(data)).encode() + b"\0" + data).hexdigest()
        if digest != expected or data[:4] != b"RIFF" or data[8:12] != b"WEBP":
            raise SystemExit(f"Original asset verification failed: {name}")
        captured[name] = data
    # Verify the complete collection before writing anything.
    dest.mkdir(parents=True, exist_ok=True)
    for name, data in captured.items():
        path = dest / name
        if path.exists() and path.read_bytes() != data:
            raise SystemExit(f"Refusing to overwrite different asset: {path}")
    for name, data in captured.items():
        (dest / name).write_bytes(data)
    print(f"Imported {len(captured)} verified original sprite sheets into {dest}")

if __name__ == "__main__":
    main()
