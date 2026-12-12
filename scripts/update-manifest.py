#!/usr/bin/env python3
import argparse
import base64
import binascii
import datetime
import hashlib
import json
from pathlib import Path
import re
import stat
import subprocess
import tempfile
from typing import NamedTuple
from urllib.parse import quote


class Platform(NamedTuple):
    bundle: str
    installer: str
    updater_names: tuple[str, ...]


PRODUCT = "Code-Goblins"
LINUX = Platform("_amd64.deb", "_amd64.deb", ("linux-x86_64-deb", "linux-x86_64"))
WINDOWS = Platform("_x64.msi", "_x64.msi", ("windows-x86_64-msi", "windows-x86_64"))
MAC = Platform("_aarch64.app.tar.gz", "_aarch64.dmg", ("darwin-aarch64-app", "darwin-aarch64"))
PLATFORMS = (LINUX, WINDOWS, MAC)
MAC_INCLUDED = "included"
MAC_ABSENT = "absent"
CHECKSUMS = "SHA256SUMS"
MANIFEST_KEYS = {"version", "notes", "pub_date", "platforms"}
PUB_DATE_FORMAT = "%Y-%m-%dT%H:%M:%SZ"
CHECKSUM_LINE = re.compile(r"([0-9a-f]{64})  ([A-Za-z0-9_.-]+)")
VERSION =re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?")
REPOSITORY = re.compile(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+")
ED25519_PUBLIC_DER = bytes.fromhex("302a300506032b6570032100")
TRUSTED_COMMENT = "trusted comment: "
PLACEHOLDER_KEY = "replace-with-the-owners-tauri-updater-public-key"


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


def app_update_key(config, encoded_key):
    try:
        settings = json.loads(Path(config).read_text(encoding="utf-8"))
    except (json.JSONDecodeError, UnicodeDecodeError):
        raise ValueError(f"{config} is not JSON") from None
    updater = settings.get("plugins", {}).get("updater", {}) if isinstance(settings, dict) else {}
    built = updater.get("pubkey") if isinstance(updater, dict) else None
    require(isinstance(built, str) and built.strip(), f"{config} gives the app no update public key under plugins.updater.pubkey")
    require(built.strip() != PLACEHOLDER_KEY,
            f"{config} still holds the placeholder update public key; put the owner's update public key there, the same "
            "key as the TAURI_UPDATER_PUBLIC_KEY repository variable")
    try:
        built_key = public_key(built)
    except ValueError as error:
        raise ValueError(f"{config}: {error}") from None
    require(built_key == public_key(encoded_key),
            f"{config} holds another update public key than the one this release is signed for, so the app would "
            "refuse every update it is offered")
    require(updater.get("requireSignedVersion") is True,
            f"{config} does not set plugins.updater.requireSignedVersion, so a signature for another version would pass")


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


def versioned(version, suffix):
    return f"{PRODUCT}_{version}{suffix}"


def unchanging(suffix):
    return f"{PRODUCT}{suffix}"


def manifest_name(version):
    return "preview.json" if "-" in version else "latest.json"


def offered(version, mac):
    require(mac in (MAC_INCLUDED, MAC_ABSENT), f"the Mac decision must be {MAC_INCLUDED} or {MAC_ABSENT}")
    require(mac == MAC_INCLUDED or "-" not in version, "a pre-release always carries the Mac app")
    return PLATFORMS if mac == MAC_INCLUDED else tuple(platform for platform in PLATFORMS if platform != MAC)


def require_release_names(version, tag, repository):
    require(VERSION.fullmatch(version), "the version must be a semantic version such as 2.0.0 or 2.0.0-rc.1")
    require(tag == f"v{version}", "the tag must be the version with a leading v")
    require(REPOSITORY.fullmatch(repository), "the repository must be owner/name")


def releases(repository):
    return f"https://github.com/{repository}/releases"


def tag_url(repository, tag):
    return f"{releases(repository)}/tag/{quote(tag, safe='')}"


def download_url(repository, tag, name):
    return f"{releases(repository)}/download/{quote(tag, safe='')}/{quote(name, safe='')}"


def bundle(folder, version, suffix):
    path = folder / versioned(version, suffix)
    require(path.is_file(), f"the update bundle {path.name} is missing from {folder}")
    return path


def write(folder, version, tag, repository, encoded_key, mac, now):
    require_release_names(version, tag, repository)
    key = public_key(encoded_key)
    platforms = offered(version, mac)
    target = folder / manifest_name(version)
    paths = [bundle(folder, version, platform.bundle) for platform in platforms]
    allowed = {target.name} | {path.name for path in paths} | {f"{path.name}.sig" for path in paths}
    unexpected = sorted(path.name for path in folder.iterdir() if path.name not in allowed)
    require(not unexpected, f"{folder} holds {', '.join(unexpected)}, which this release does not offer")
    entries = {}
    for platform, path in zip(platforms, paths):
        signature_path = path.with_name(path.name + ".sig")
        require(signature_path.is_file(), f"{path.name} has no signature")
        encoded = signature_path.read_text(encoding="ascii").strip()
        fields = signed_fields(verified_comment(encoded, file_digest(path), key))
        require(fields.get("file") == path.name, f"the signature of {path.name} names another file")
        require(fields.get("version") == version, f"the signature of {path.name} is not bound to version {version}")
        entry = {"signature": encoded, "url": download_url(repository, tag, path.name)}
        for name in platform.updater_names:
            entries[name] = entry
    manifest = {
        "version": version,
        "notes": tag_url(repository, tag),
        "pub_date": now.strftime(PUB_DATE_FORMAT),
        "platforms": entries,
    }
    with target.open("x", encoding="utf-8") as stream:
        json.dump(manifest, stream, indent=2, sort_keys=True)
        stream.write("\n")
    return target


def check_release(folder, version, tag, repository, mac):
    require_release_names(version, tag, repository)
    platforms = offered(version, mac)
    manifest = manifest_name(version)
    copies = {unchanging(platform.installer): versioned(version, platform.installer) for platform in platforms}
    listed = {manifest, *copies}
    for platform in platforms:
        name = versioned(version, platform.bundle)
        listed |= {versioned(version, platform.installer), name, f"{name}.sig"}
    paths = list(folder.iterdir())
    irregular = sorted(path.name for path in paths if not stat.S_ISREG(path.lstat().st_mode))
    require(not irregular, f"the release holds {', '.join(irregular)}, which must each be a regular file and not a link")
    present = {path.name for path in paths}
    missing = sorted((listed | {CHECKSUMS}) - present)
    require(not missing, f"the release lacks {', '.join(missing)}")
    surplus = sorted(present - listed - {CHECKSUMS})
    require(not surplus, f"the release holds {', '.join(surplus)}, which the Mac decision {mac} does not offer")
    text = (folder / CHECKSUMS).read_bytes().decode("ascii")
    require(text.endswith("\n"), f"{CHECKSUMS} does not end with a line break")
    sums = {}
    for line in text[:-1].split("\n"):
        match = CHECKSUM_LINE.fullmatch(line)
        require(match is not None, f"{CHECKSUMS} holds a line that is not a SHA-256, two spaces and a file name")
        digest, name = match.groups()
        require(name not in sums, f"{CHECKSUMS} lists {name} twice")
        sums[name] = digest
    unlisted = sorted(listed - sums.keys())
    require(not unlisted, f"{CHECKSUMS} does not list {', '.join(unlisted)}")
    surplus = sorted(sums.keys() - listed)
    require(not surplus, f"{CHECKSUMS} lists {', '.join(surplus)}, which the Mac decision {mac} does not offer")
    for copy, original in copies.items():
        require(sums[copy] == sums[original], f"{CHECKSUMS} does not list {copy} with the SHA-256 of {original}")
    offer = json.loads((folder / manifest).read_text(encoding="utf-8"))
    require(isinstance(offer, dict), f"{manifest} is not a JSON object")
    require(offer.keys() == MANIFEST_KEYS,
            f"{manifest} has the top-level keys {', '.join(sorted(offer))}, not {', '.join(sorted(MANIFEST_KEYS))}")
    require(offer["version"] == version and isinstance(offer["platforms"], dict),
            f"{manifest} is not an update manifest for version {version}")
    require(offer["notes"] == tag_url(repository, tag),
            f"{manifest} gives notes that are not this release's own address, {tag_url(repository, tag)}")
    try:
        datetime.datetime.strptime(offer["pub_date"], PUB_DATE_FORMAT)
    except (TypeError, ValueError):
        raise ValueError(f"{manifest} gives a pub_date that is not a date and time such as 2026-12-08T12:00:00Z") from None
    entries = {}
    for platform in platforms:
        name = versioned(version, platform.bundle)
        entry = {"signature": (folder / f"{name}.sig").read_text(encoding="ascii").strip(),
                 "url": download_url(repository, tag, name)}
        for updater_name in platform.updater_names:
            entries[updater_name] = entry
    surplus = sorted(offer["platforms"].keys() - entries.keys())
    require(not surplus, f"{manifest} offers {', '.join(surplus)}, which the Mac decision {mac} does not offer")
    require(offer["platforms"] == entries, f"{manifest} does not offer exactly the signed update bundles of this release")


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Write the Tauri update manifest once every update bundle's signature verifies, check that a "
                    "release folder holds exactly the files, SHA256SUMS lines and update entries its Mac decision offers, "
                    "or check that the app carries the release's update public key.")
    actions = parser.add_subparsers(dest="action", required=True)
    write_action = actions.add_parser(
        "write", help="verify each update bundle's signature against the update public key and write latest.json for "
                      "a stable version or preview.json for a pre-release")
    check_action = actions.add_parser(
        "check", help="check that the release folder holds exactly the files, SHA256SUMS lines and update entries of "
                      "its Mac decision")
    for action in (write_action, check_action):
        action.add_argument("--folder", type=Path, required=True)
        action.add_argument("--version", required=True)
        action.add_argument("--tag", required=True)
        action.add_argument("--repository", required=True)
        action.add_argument("--mac", choices=(MAC_INCLUDED, MAC_ABSENT), required=True)
    write_action.add_argument("--public-key", required=True)
    key_action = actions.add_parser(
        "key", help="refuse an app whose update public key is the placeholder or another key than the release's")
    key_action.add_argument("--config", type=Path, required=True)
    key_action.add_argument("--public-key", required=True)
    args = parser.parse_args(argv)
    if args.action == "key":
        try:
            app_update_key(args.config, args.public_key)
        except (ValueError, OSError) as error:
            parser.exit(2, f"App update key refused: {error}\n")
        print("The app checks updates against the update public key this release is signed for.")
    elif args.action == "write":
        try:
            target = write(args.folder, args.version, args.tag, args.repository, args.public_key, args.mac,
                           datetime.datetime.now(datetime.timezone.utc))
        except (ValueError, OSError, subprocess.TimeoutExpired) as error:
            parser.exit(2, f"Update manifest refused: {error}\n")
        print(f"Wrote {target.name}; every update signature verifies against the update public key.")
    else:
        try:
            check_release(args.folder, args.version, args.tag, args.repository, args.mac)
        except (ValueError, OSError) as error:
            parser.exit(2, f"Release refused: {error}\n")
        print(f"The release holds exactly the files, SHA256SUMS lines and update entries of the Mac decision {args.mac}.")


if __name__ == "__main__":
    main()
