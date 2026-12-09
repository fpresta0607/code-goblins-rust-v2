#!/usr/bin/env python3
"""Sign/verify development archives with an externally trusted Ed25519 key.

No key generation, download, extraction, installation, engine restart, or
production qualification is performed by this tool. A verified manifest is
not a platform code-signing certificate or an automatic-update authorization.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tempfile

MAX_MANIFEST = 16 * 1024
MAX_ARCHIVE = 2 * 1024 * 1024 * 1024
CHANNEL = "development"
PLATFORMS = {"linux-x86_64", "linux-aarch64", "darwin-x86_64", "darwin-arm64"}
FIELDS = {"schema", "channel", "platform", "source_commit", "archive", "bytes", "sha256"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_regular(path, limit, private=False):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        metadata = os.fstat(stream.fileno())
        require(stat.S_ISREG(metadata.st_mode), "expected a regular file")
        require(metadata.st_size <= limit, "file exceeds permitted size")
        if private:
            require(metadata.st_uid == os.geteuid() and not metadata.st_mode & 0o077, "private key must be owned by this user and deny group/other access")
        data = stream.read(limit + 1)
        require(len(data) <= limit, "file exceeds permitted size")
        return data


def archive_hash(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        before = os.fstat(stream.fileno())
        require(stat.S_ISREG(before.st_mode) and 0 < before.st_size <= MAX_ARCHIVE, "invalid archive size or type")
        digest = hashlib.sha256()
        length = 0
        while chunk := stream.read(1024 * 1024):
            length += len(chunk)
            require(length <= MAX_ARCHIVE, "archive exceeds limit")
            digest.update(chunk)
        after = os.fstat(stream.fileno())
        require(length == before.st_size == after.st_size and before.st_mtime_ns == after.st_mtime_ns and before.st_ctime_ns == after.st_ctime_ns, "archive changed while hashing")
        return length, digest.hexdigest()


def valid_commit(value):
    return isinstance(value, str) and bool(re.fullmatch(r"[a-f0-9]{40}|[a-f0-9]{64}", value))


def canonical(value):
    return (json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=True) + "\n").encode("ascii")


def validate_manifest(value):
    require(isinstance(value, dict) and set(value) == FIELDS, "invalid manifest fields")
    require(type(value["schema"]) is int and value["schema"] == 1 and value["channel"] == CHANNEL and value["platform"] in PLATFORMS, "unsupported manifest schema/channel/platform")
    require(valid_commit(value["source_commit"]), "expected exact full Git commit")
    require(isinstance(value["archive"], str) and bool(re.fullmatch(r"code-goblins-v2-dev-[A-Za-z0-9_.-]+\.tar\.gz", value["archive"])), "invalid development archive name")
    require(type(value["bytes"]) is int and 0 < value["bytes"] <= MAX_ARCHIVE, "invalid archive length")
    require(isinstance(value["sha256"], str) and bool(re.fullmatch(r"[a-f0-9]{64}", value["sha256"])), "invalid SHA-256")
    return value


def openssl(*args):
    # No shell, no network, no password prompts. Never print key material.
    result = subprocess.run(["openssl", *map(str, args)], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=15, check=False)
    require(result.returncode == 0, "OpenSSL signing or verification failed")
    return result.stdout


def require_ed25519(path, public=False):
    args = ["pkey", "-in", path, "-pubout", "-outform", "DER"]
    if public:
        args.append("-pubin")
    # RFC 8410 Ed25519 SubjectPublicKeyInfo: OID 1.3.101.112, no parameters.
    der = openssl(*args)
    require(len(der) == 44 and der.startswith(bytes.fromhex("302a300506032b6570032100")), "expected Ed25519 key")


def describe(archive, commit, platform):
    size, digest = archive_hash(archive)
    return validate_manifest({"schema": 1, "channel": CHANNEL, "platform": platform, "source_commit": commit, "archive": archive.name, "bytes": size, "sha256": digest})


def write_manifest(archive, commit, platform, manifest):
    require(not manifest.exists(), "refusing to overwrite manifest")
    value = describe(archive, commit, platform)
    publish_new(manifest, canonical(value))
    return value


def sign(archive, commit, platform, key, manifest, signature):
    require(not manifest.exists() and not signature.exists() and manifest.absolute() != signature.absolute(), "refusing to overwrite signature or manifest")
    private = read_regular(key, MAX_MANIFEST, private=True)
    value = describe(archive, commit, platform)
    # Sign an immutable snapshot; temporary private key copy is owner-only
    # and never included in the output package. It is deleted on exit.
    with tempfile.TemporaryDirectory() as root:
        root = Path(root)
        payload = root / "manifest.json"
        sig = root / "manifest.sig"
        private_path = root / "private.pem"
        private_path.write_bytes(private)
        private_path.chmod(0o600)
        require_ed25519(private_path)
        payload.write_bytes(canonical(value))
        openssl("pkeyutl", "-sign", "-rawin", "-inkey", private_path, "-in", payload, "-out", sig)
        sig_bytes = read_regular(sig, 64)
        require(len(sig_bytes) == 64, "expected a 64-byte Ed25519 signature")
        # Stage beside each target, then publish with no-clobber hard links.
        publish_new(manifest, payload.read_bytes())
        try:
            publish_new(signature, sig_bytes)
        except Exception:
            manifest.unlink(missing_ok=True)
            raise
    return value


def publish_new(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".goblins-release-", delete=False) as tmp:
        staged = Path(tmp.name)
        try:
            tmp.write(data)
            tmp.flush()
            os.fsync(tmp.fileno())
            os.link(staged, path)
        finally:
            staged.unlink(missing_ok=True)


def verify(archive, expected_commit, platform, public_key, manifest, signature):
    require(valid_commit(expected_commit) and platform in PLATFORMS, "explicit expected commit and platform are required")
    public = read_regular(public_key, MAX_MANIFEST)
    body = read_regular(manifest, MAX_MANIFEST)
    sig = read_regular(signature, 64)
    require(len(sig) == 64, "expected a 64-byte Ed25519 signature")
    with tempfile.TemporaryDirectory() as root:
        root = Path(root)
        (root / "public.pem").write_bytes(public)
        (root / "manifest.json").write_bytes(body)
        (root / "manifest.sig").write_bytes(sig)
        require_ed25519(root / "public.pem", public=True)
        openssl("pkeyutl", "-verify", "-pubin", "-rawin", "-inkey", root / "public.pem", "-in", root / "manifest.json", "-sigfile", root / "manifest.sig")
    value = validate_manifest(json.loads(body))
    require(body == canonical(value), "noncanonical manifest")
    require(value["source_commit"] == expected_commit and value["platform"] == platform, "wrong expected commit or platform")
    require(value["archive"] == archive.name, "archive filename does not match manifest")
    length, digest = archive_hash(archive)
    require(value["bytes"] == length and value["sha256"] == digest, "archive integrity check failed")
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["manifest", "sign", "verify"])
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--platform", choices=sorted(PLATFORMS), required=True)
    parser.add_argument("--key", type=Path, help="sign: private key; verify: independently trusted public key")
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--signature", type=Path)
    args = parser.parse_args()
    try:
        if args.action == "manifest":
            result = write_manifest(args.archive, args.commit, args.platform, args.manifest)
        else:
            require(args.key is not None and args.signature is not None, f"{args.action} needs --key and --signature")
            operation = sign if args.action == "sign" else verify
            result = operation(args.archive, args.commit, args.platform, args.key, args.manifest, args.signature)
        print(json.dumps(result, indent=2))
        print("Development archive only; no installation or production certification performed.")
    except (ValueError, OSError, TypeError, subprocess.TimeoutExpired) as exc:
        parser.exit(2, f"Release manifest refused: {exc}\n")


if __name__ == "__main__":
    main()
