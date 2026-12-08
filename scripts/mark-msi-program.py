#!/usr/bin/env python3
import argparse
from pathlib import Path

UNKNOWN = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
MSI = b"__TAURI_BUNDLE_TYPE_VAR_MSI"


def mark(path):
    data = path.read_bytes()
    count = data.count(UNKNOWN)
    if count != 1:
        raise ValueError(f"expected one bundle type marker in {path.name}, found {count}")
    path.write_bytes(data.replace(UNKNOWN, MSI))


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Mark a Tauri program as installed from an MSI, as the Tauri bundler does, so it can be signed "
                    "before it is bundled.")
    parser.add_argument("program", type=Path)
    args = parser.parse_args(argv)
    try:
        mark(args.program)
    except (ValueError, OSError) as error:
        parser.exit(2, f"Program not marked: {error}\n")


if __name__ == "__main__":
    main()
