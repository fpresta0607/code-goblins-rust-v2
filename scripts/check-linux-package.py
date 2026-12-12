#!/usr/bin/env python3
import argparse
import hashlib
import json
import re
import subprocess
import tarfile
from pathlib import Path

CONFIG = Path(__file__).resolve().parent.parent / "apps/desktop/src-tauri/tauri.conf.json"
RUNTIME = "usr/lib/Code Goblins/runtime/"
CARRIED = ("goblinsd", "herdr-core", "web/index.html")


def required(config=CONFIG):
    return json.loads(Path(config).read_text(encoding="utf-8"))["bundle"]["linux"]["deb"]["depends"]


def alternatives(group):
    return {re.split(r"[\s(:]", choice.strip(), maxsplit=1)[0] for choice in group.split("|")}


def digest(stream):
    hashed = hashlib.sha256()
    for block in iter(lambda: stream.read(1 << 20), b""):
        hashed.update(block)
    return hashed.hexdigest()


def problems(package, herdr, config=CONFIG):
    found = []
    depends = subprocess.run(["dpkg-deb", "--field", str(package), "Depends"],
                             capture_output=True, text=True, check=True).stdout
    listed = [alternatives(group) for group in depends.split(",")]
    for name in required(config):
        if not any(alternatives(name) <= group for group in listed):
            found.append(f"Depends does not name {name}")
    with Path(herdr).open("rb") as verified:
        expected = digest(verified)
    carried = {}
    with subprocess.Popen(["dpkg-deb", "--fsys-tarfile", str(package)], stdout=subprocess.PIPE) as files:
        with tarfile.open(fileobj=files.stdout, mode="r|") as archive:
            for member in archive:
                path = member.name.removeprefix("./")
                name = path.removeprefix(RUNTIME)
                if path.startswith(RUNTIME) and name in CARRIED and member.isfile():
                    carried[name] = (member.mode, digest(archive.extractfile(member)) if name == "herdr-core" else None)
        digest(files.stdout)
    if files.returncode != 0:
        raise subprocess.CalledProcessError(files.returncode, files.args)
    found += [f"the package does not carry {name}" for name in CARRIED if name not in carried]
    for name in ("goblinsd", "herdr-core"):
        if name in carried and carried[name][0] & 0o111 == 0:
            found.append(f"{name} is not executable in the package")
    if "herdr-core" in carried and carried["herdr-core"][1] != expected:
        found.append("the package carries a Herdr Core other than the verified one")
    return found


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Check that a built Debian package carries the engine, Home and the verified Herdr Core, "
                    "and depends on every package tauri.conf.json names.")
    parser.add_argument("package", type=Path)
    parser.add_argument("--herdr", type=Path, required=True, help="The Herdr Core whose checksum was verified")
    args = parser.parse_args(argv)
    found = problems(args.package, args.herdr)
    if found:
        parser.exit(1, "".join(f"{problem}\n" for problem in found))
    print(f"{args.package.name} carries the engine, Home and Herdr Core and depends on {', '.join(required())}")


if __name__ == "__main__":
    main()
