#!/usr/bin/env python3
import argparse
import base64
import binascii
import datetime
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
from urllib.parse import quote

BUNDLE_PREFIX = "Code-Goblins_"
PLATFORMS = (
    ("_amd64.deb", ("linux-x86_64-deb", "linux-x86_64")),
    ("_x64.msi", ("windows-x86_64-msi", "windows-x86_64")),
    ("_aarch64.app.tar.gz", ("darwin-aarch64-app", "darwin-aarch64")),
)
VERSION = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?")
REPOSITORY = re.compile(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+")
ED25519_PUBLIC_DER = bytes.fromhex("302a300506032b6570032100")
TRUSTED_COMMENT = "trusted comment: "


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unwrap(encoded, what):
    try:
        return base64.b64decode(encoded.strip(), validate=True).decode("utf-8").splitlines()
    except (binascii.Error, UnicodeDecodeError):
        raise ValueError(f"{what} is not base64-encoded minisign text") from None


def decode_line(line, size, what):
    try:
        value = base64.b64decode(line, validate=True)
    except binascii.Error:
        raise ValueError(f"{what} is not base64") from None
    require(len(value) == size, f"{what} has the wrong length")
    return value


def public_key(encoded):
    lines = unwrap(encoded, "the update public key")
    require(len(lines) == 2 and lines[0].startswith("untrusted comment:"), "the update public key is not a minisign public key")
    value = decode_line(lines[1], 42, "the update public key")
    require(value[:2] == b"Ed", "the update public key is not an Ed25519 minisign key")
    return value[2:10], value[10:]


def ed25519_verifies(key, message, signature):
    with tempfile.TemporaryDirectory() as root:
        root = Path(root)
        (root / "key.der").write_bytes(ED25519_PUBLIC_DER + key)
        (root / "message").write_bytes(message)
        (root / "signature").write_bytes(signature)
        result = subprocess.run(
            ["openssl", "pkeyutl", "-verify", "-pubin", "-keyform", "DER", "-inkey", root / "key.der",
             "-rawin", "-in", root / "message", "-sigfile", root / "signature"],
            stdin=subprocess.DEVNULL, capture_output=True, timeout=15, check=False)
        return result.returncode == 0


def verified_comment(encoded_signature, digest, key):
    keynum, raw_key = key
    lines = unwrap(encoded_signature, "the signature")
    require(len(lines) == 4 and lines[0].startswith("untrusted comment:") and lines[2].startswith(TRUSTED_COMMENT),
            "the signature is not a minisign signature")
    value = decode_line(lines[1], 74, "the signature")
    require(value[:2] == b"ED", "the signature is not a prehashed minisign signature")
    require(value[2:10] == keynum, "the signature was made with another key than the update public key")
    signature = value[10:]
    comment = lines[2][len(TRUSTED_COMMENT):]
    comment_signature = decode_line(lines[3], 64, "the signed comment's signature")
    require(ed25519_verifies(raw_key, digest, signature), "the signature does not verify against the update public key")
    require(ed25519_verifies(raw_key, signature + comment.encode("utf-8"), comment_signature),
            "the signed comment does not verify against the update public key")
    return comment


def signed_fields(comment):
    fields = {}
    for part in comment.split("\t"):
        name, separator, value = part.partition(":")
        require(separator and name not in fields, "the signed comment is malformed")
        fields[name] = value
    return fields


def file_digest(path):
    digest = hashlib.blake2b(digest_size=64)
    with path.open("rb") as stream:
        while chunk := stream.read(1024 * 1024):
            digest.update(chunk)
    return digest.digest()


def bundle(folder, version, suffix):
    path = folder / f"{BUNDLE_PREFIX}{version}{suffix}"
    require(path.is_file(), f"the update bundle {path.name} is missing from {folder}")
    return path


def write(folder, version, tag, repository, encoded_key, now):
    require(VERSION.fullmatch(version), "the version must be a semantic version such as 2.0.0 or 2.0.0-rc.1")
    require(tag == f"v{version}", "the tag must be the version with a leading v")
    require(REPOSITORY.fullmatch(repository), "the repository must be owner/name")
    key = public_key(encoded_key)
    platforms = {}
    release = f"https://github.com/{repository}/releases"
    for suffix, names in PLATFORMS:
        path = bundle(folder, version, suffix)
        signature_path = path.with_name(path.name + ".sig")
        require(signature_path.is_file(), f"{path.name} has no signature")
        encoded = signature_path.read_text(encoding="ascii").strip()
        fields = signed_fields(verified_comment(encoded, file_digest(path), key))
        require(fields.get("file") == path.name, f"the signature of {path.name} names another file")
        require(fields.get("version") == version, f"the signature of {path.name} is not bound to version {version}")
        entry = {"signature": encoded, "url": f"{release}/download/{quote(tag, safe='')}/{quote(path.name, safe='')}"}
        for name in names:
            platforms[name] = entry
    manifest = {
        "version": version,
        "notes": f"{release}/tag/{quote(tag, safe='')}",
        "pub_date": now.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }
    target = folder / ("preview.json" if "-" in version else "latest.json")
    with target.open("x", encoding="utf-8") as stream:
        json.dump(manifest, stream, indent=2, sort_keys=True)
        stream.write("\n")
    return target


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Verify each update bundle's signature against the update public key and write the Tauri update "
                    "manifest: latest.json for a stable version, preview.json for a pre-release.")
    parser.add_argument("--folder", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--repository", required=True)
    parser.add_argument("--public-key", required=True)
    args = parser.parse_args(argv)
    try:
        target = write(args.folder, args.version, args.tag, args.repository, args.public_key,
                       datetime.datetime.now(datetime.timezone.utc))
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        parser.exit(2, f"Update manifest refused: {error}\n")
    print(f"Wrote {target.name}; every update signature verifies against the update public key.")


if __name__ == "__main__":
    main()
