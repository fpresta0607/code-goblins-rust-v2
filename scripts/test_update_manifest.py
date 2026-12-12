import base64
import contextlib
import datetime
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("update_manifest", Path(__file__).with_name("update-manifest.py"))
MANIFEST = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MANIFEST)

MINISIGN_VERIFY_PREHASHED_KEY = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3"
MINISIGN_VERIFY_PREHASHED_SIGNATURE = "\n".join([
    "untrusted comment: signature from minisign secret key",
    "RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=",
    "trusted comment: timestamp:1556193335\tfile:test",
    "y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==",
])
NOW = datetime.datetime(2026, 12, 8, 12, 0, tzinfo=datetime.timezone.utc)
REPOSITORY = "example/code-goblins"


def wrap(text):
    return base64.b64encode(text.encode("utf-8")).decode("ascii")


def openssl(*args):
    return subprocess.run(["openssl", *map(str, args)], check=True, capture_output=True).stdout


class Signer:
    def __init__(self, root, keynum=None):
        self.root = root
        self.private = root / f"private-{os.urandom(4).hex()}.pem"
        openssl("genpkey", "-algorithm", "ED25519", "-out", self.private)
        raw_public = openssl("pkey", "-in", self.private, "-pubout", "-outform", "DER")[-32:]
        self.keynum = keynum or os.urandom(8)
        self.public = wrap("untrusted comment: minisign public key\n"
                           + base64.b64encode(b"Ed" + self.keynum + raw_public).decode("ascii") + "\n")

    def raw_sign(self, message):
        path = self.root / "message.bin"
        path.write_bytes(message)
        return openssl("pkeyutl", "-sign", "-inkey", self.private, "-rawin", "-in", path)

    def sign(self, path, comment):
        signature = self.raw_sign(hashlib.blake2b(path.read_bytes(), digest_size=64).digest())
        comment_signature = self.raw_sign(signature + comment.encode("utf-8"))
        text = "\n".join([
            "untrusted comment: signature from tauri secret key",
            base64.b64encode(b"ED" + self.keynum + signature).decode("ascii"),
            f"trusted comment: {comment}",
            base64.b64encode(comment_signature).decode("ascii"),
        ]) + "\n"
        path.with_name(path.name + ".sig").write_text(wrap(text), encoding="ascii")


class ReferenceSignatureTests(unittest.TestCase):
    def key(self):
        return MANIFEST.public_key(wrap(f"untrusted comment: minisign public key\n{MINISIGN_VERIFY_PREHASHED_KEY}\n"))

    def test_minisign_reference_signature_verifies(self):
        digest = hashlib.blake2b(b"test", digest_size=64).digest()

        comment = MANIFEST.verified_comment(wrap(MINISIGN_VERIFY_PREHASHED_SIGNATURE), digest, self.key())

        self.assertEqual(comment, "timestamp:1556193335\tfile:test")

    def test_minisign_reference_signature_rejects_other_data(self):
        digest = hashlib.blake2b(b"tesT", digest_size=64).digest()

        with self.assertRaisesRegex(ValueError, "does not verify"):
            MANIFEST.verified_comment(wrap(MINISIGN_VERIFY_PREHASHED_SIGNATURE), digest, self.key())


class AppUpdateKeyTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.signer = Signer(self.root)
        self.config = self.root / "tauri.conf.json"

    def app(self, pubkey, require_signed_version=True):
        updater = {"pubkey": pubkey, "requireSignedVersion": require_signed_version}
        self.config.write_text(json.dumps({"version": "2.0.0", "plugins": {"updater": updater}}), encoding="utf-8")

    def refuse(self, message):
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors), self.assertRaises(SystemExit) as raised:
            MANIFEST.main(["key", "--config", str(self.config), "--public-key", self.signer.public])
        self.assertEqual(raised.exception.code, 2)
        self.assertIn("App update key refused: ", errors.getvalue())
        self.assertRegex(errors.getvalue(), message)

    def test_the_app_and_the_desktop_crate_name_the_same_placeholder_key(self):
        repository = Path(__file__).resolve().parent.parent
        shipped = json.loads((repository / "apps/desktop/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        crate = (repository / "apps/desktop/update/src/key.rs").read_text(encoding="utf-8")

        self.assertIn(f'"{MANIFEST.PLACEHOLDER_KEY}"', crate)
        built = shipped["plugins"]["updater"]["pubkey"]
        if built != MANIFEST.PLACEHOLDER_KEY:
            MANIFEST.public_key(built)
        self.assertIs(shipped["plugins"]["updater"]["requireSignedVersion"], True)

    def test_refuses_to_ship_an_app_that_still_holds_the_placeholder_key(self):
        self.app(MANIFEST.PLACEHOLDER_KEY)

        self.refuse("still holds the placeholder update public key")

    def test_refuses_an_app_whose_key_is_another_than_the_release_is_signed_for(self):
        self.app(Signer(self.root).public)

        self.refuse("another update public key than the one this release is signed for")

    def test_refuses_an_app_with_no_key_or_a_key_that_is_not_minisign(self):
        for pubkey, message in (("", "no update public key"), (None, "no update public key"),
                                (wrap("not a key\n"), "is not a minisign public key")):
            with self.subTest(pubkey=pubkey):
                self.app(pubkey)

                self.refuse(message)

    def test_refuses_an_app_that_would_accept_a_signature_for_another_version(self):
        self.app(self.signer.public, require_signed_version=False)

        self.refuse("requireSignedVersion")

    def test_accepts_an_app_that_carries_the_key_the_release_is_signed_for(self):
        self.app(self.signer.public)
        output = io.StringIO()

        with contextlib.redirect_stdout(output):
            MANIFEST.main(["key", "--config", str(self.config), "--public-key", self.signer.public])

        self.assertIn("update public key this release is signed for", output.getvalue())


class UpdateManifestTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.folder = self.root / "release"
        self.folder.mkdir()
        self.signer = Signer(self.root)

    def bundles(self, version, platforms=MANIFEST.PLATFORMS):
        return [self.folder / f"Code-Goblins_{version}{platform.bundle}" for platform in platforms]

    def release(self, version, signer=None, platforms=MANIFEST.PLATFORMS):
        for path in self.bundles(version, platforms):
            path.write_bytes(f"fixture bundle {path.name}".encode("utf-8"))
            (signer or self.signer).sign(path, f"timestamp:1\tfile:{path.name}\tversion:{version}")

    def empty(self):
        for path in self.folder.iterdir():
            path.unlink()

    def write(self, version="2.0.0", mac=MANIFEST.MAC_INCLUDED):
        return MANIFEST.write(self.folder, version, f"v{version}", REPOSITORY, self.signer.public, mac, NOW)

    def test_manifest_offers_each_bundle_under_both_updater_keys_on_its_channel(self):
        for version, channel in (("2.0.0", "latest.json"), ("2.0.0-1", "preview.json")):
            with self.subTest(version=version):
                self.empty()
                self.release(version)

                target = self.write(version)

                self.assertEqual(target.name, channel)
                self.assertEqual(sorted(path.name for path in self.folder.glob("*.json")), [channel])
                manifest = json.loads(target.read_text(encoding="utf-8"))
                self.assertEqual(manifest["version"], version)
                self.assertEqual(manifest["pub_date"], "2026-12-08T12:00:00Z")
                self.assertEqual(manifest["notes"], f"https://github.com/{REPOSITORY}/releases/tag/v{version}")
                for platform, path in zip(MANIFEST.PLATFORMS, self.bundles(version)):
                    expected = {
                        "signature": path.with_name(path.name + ".sig").read_text(encoding="ascii").strip(),
                        "url": f"https://github.com/{REPOSITORY}/releases/download/v{version}/{path.name}",
                    }
                    for name in platform.updater_names:
                        self.assertEqual(manifest["platforms"][name], expected)
                self.assertEqual(len(manifest["platforms"]), 6)

    def test_manifest_offers_the_mac_exactly_when_the_mac_is_included(self):
        cases = {
            MANIFEST.MAC_INCLUDED: ["darwin-aarch64", "darwin-aarch64-app", "linux-x86_64", "linux-x86_64-deb",
                                    "windows-x86_64", "windows-x86_64-msi"],
            MANIFEST.MAC_ABSENT: ["linux-x86_64", "linux-x86_64-deb", "windows-x86_64", "windows-x86_64-msi"],
        }
        for mac, names in cases.items():
            with self.subTest(mac=mac):
                self.empty()
                self.release("2.0.0", platforms=MANIFEST.offered("2.0.0", mac))

                manifest = json.loads(self.write(mac=mac).read_text(encoding="utf-8"))

                self.assertEqual(sorted(manifest["platforms"]), names)

    def test_refuses_a_mac_bundle_or_signature_when_the_mac_is_absent(self):
        bundle = "Code-Goblins_2.0.0_aarch64.app.tar.gz"
        cases = {"bundle and signature": (), "bundle alone": (f"{bundle}.sig",), "signature alone": (bundle,)}
        for label, removed in cases.items():
            with self.subTest(label):
                self.empty()
                self.release("2.0.0")
                for name in removed:
                    (self.folder / name).unlink()

                with self.assertRaisesRegex(ValueError, "which this release does not offer"):
                    self.write(mac=MANIFEST.MAC_ABSENT)
                self.assertEqual(list(self.folder.glob("*.json")), [])

    def test_refuses_a_missing_mac_bundle_when_the_mac_is_included(self):
        self.release("2.0.0", platforms=(MANIFEST.LINUX, MANIFEST.WINDOWS))

        with self.assertRaisesRegex(ValueError, "Code-Goblins_2.0.0_aarch64.app.tar.gz is missing"):
            self.write(mac=MANIFEST.MAC_INCLUDED)

    def test_refuses_a_pre_release_without_the_mac_and_any_other_mac_decision(self):
        self.release("2.0.0-1", platforms=(MANIFEST.LINUX, MANIFEST.WINDOWS))
        cases = {
            MANIFEST.MAC_ABSENT: "a pre-release always carries the Mac app",
            "": "the Mac decision must be",
            "Included": "the Mac decision must be",
            "none": "the Mac decision must be",
        }
        for mac, message in cases.items():
            with self.subTest(mac=mac), self.assertRaisesRegex(ValueError, message):
                self.write("2.0.0-1", mac=mac)
        self.assertEqual(list(self.folder.glob("*.json")), [])

    def test_rejects_signatures_the_update_public_key_does_not_verify(self):
        cases = {
            "another key": Signer(self.root),
            "does not verify": Signer(self.root, keynum=self.signer.keynum),
        }
        for message, signer in cases.items():
            with self.subTest(message=message):
                self.release("2.0.0", signer)

                with self.assertRaisesRegex(ValueError, message):
                    self.write()

    def test_rejects_a_bundle_changed_after_signing(self):
        self.release("2.0.0")
        self.bundles("2.0.0")[1].write_bytes(b"changed after signing")

        with self.assertRaisesRegex(ValueError, "does not verify"):
            self.write()

    def test_rejects_a_signed_comment_changed_after_signing(self):
        self.release("2.0.0")
        signature = self.bundles("2.0.0")[0].with_name("Code-Goblins_2.0.0_amd64.deb.sig")
        text = base64.b64decode(signature.read_text(encoding="ascii")).decode("utf-8")
        signature.write_text(wrap(text.replace("version:2.0.0", "version:2.0.1")), encoding="ascii")

        with self.assertRaisesRegex(ValueError, "signed comment does not verify"):
            self.write()

    def test_rejects_a_signature_bound_to_another_file_or_version(self):
        cases = {
            "names another file": "timestamp:1\tfile:Code-Goblins_1.9.0_amd64.deb\tversion:2.0.0",
            "not bound to version": "timestamp:1\tfile:Code-Goblins_2.0.0_amd64.deb\tversion:1.9.0",
            "not bound to version 2.0.0": "timestamp:1\tfile:Code-Goblins_2.0.0_amd64.deb",
            "malformed": "timestamp:1\tfile:Code-Goblins_2.0.0_amd64.deb\tversion:2.0.0\tversion:2.0.0",
        }
        for message, comment in cases.items():
            with self.subTest(message=message):
                self.release("2.0.0")
                self.signer.sign(self.bundles("2.0.0")[0], comment)

                with self.assertRaisesRegex(ValueError, message):
                    self.write()

    def test_rejects_a_missing_or_misnamed_bundle_and_a_missing_signature(self):
        def remove_bundle():
            self.bundles("2.0.0")[0].unlink()

        def rename_bundle():
            self.bundles("2.0.0")[1].rename(self.folder / "Code-Goblins_2.0.1_x64.msi")

        def remove_signature():
            self.bundles("2.0.0")[2].with_name("Code-Goblins_2.0.0_aarch64.app.tar.gz.sig").unlink()

        cases = {
            "Code-Goblins_2.0.0_amd64.deb is missing": remove_bundle,
            "Code-Goblins_2.0.0_x64.msi is missing": rename_bundle,
            "has no signature": remove_signature,
        }
        for message, change in cases.items():
            with self.subTest(message=message):
                self.empty()
                self.release("2.0.0")
                change()

                with self.assertRaisesRegex(ValueError, message):
                    self.write()

    def test_rejects_a_bad_version_tag_repository_or_public_key(self):
        self.release("2.0.0")
        cases = {
            "semantic version": ("2.0", "v2.0", REPOSITORY, self.signer.public),
            "leading v": ("2.0.0", "2.0.0", REPOSITORY, self.signer.public),
            "owner/name": ("2.0.0", "v2.0.0", "code-goblins", self.signer.public),
            "not base64": ("2.0.0", "v2.0.0", REPOSITORY, "not a key"),
        }
        for message, (version, tag, repository, key) in cases.items():
            with self.subTest(message=message):
                with self.assertRaisesRegex(ValueError, message):
                    MANIFEST.write(self.folder, version, tag, repository, key, MANIFEST.MAC_INCLUDED, NOW)

    def test_refuses_to_overwrite_a_manifest(self):
        self.release("2.0.0")
        self.write()

        with self.assertRaises(FileExistsError):
            self.write()


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class ReleaseCheckTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.signer = Signer(self.root)

    def build(self, version, mac):
        folder = Path(tempfile.mkdtemp(dir=self.root))
        platforms = MANIFEST.offered(version, mac)
        for platform in platforms:
            bundle = folder / f"Code-Goblins_{version}{platform.bundle}"
            bundle.write_bytes(f"fixture bundle {bundle.name}".encode("utf-8"))
            self.signer.sign(bundle, f"timestamp:1\tfile:{bundle.name}\tversion:{version}")
        MANIFEST.write(folder, version, f"v{version}", REPOSITORY, self.signer.public, mac, NOW)
        for platform in platforms:
            installer = folder / f"Code-Goblins_{version}{platform.installer}"
            if not installer.exists():
                installer.write_bytes(b"fixture disk image")
        lines = [f"{sha256(path)}  {path.name}" for path in sorted(folder.iterdir())]
        for platform in platforms:
            copy = folder / f"Code-Goblins{platform.installer}"
            shutil.copyfile(folder / f"Code-Goblins_{version}{platform.installer}", copy)
            lines.append(f"{sha256(copy)}  {copy.name}")
        (folder / "SHA256SUMS").write_bytes(("\n".join(lines) + "\n").encode("ascii"))
        return folder

    def check(self, folder, version, mac):
        MANIFEST.check_release(folder, version, f"v{version}", REPOSITORY, mac)

    def test_accepts_the_release_each_mac_decision_describes(self):
        expected = {
            ("2.0.0", MANIFEST.MAC_INCLUDED): 12,
            ("2.0.0", MANIFEST.MAC_ABSENT): 8,
            ("2.0.0-1", MANIFEST.MAC_INCLUDED): 12,
        }
        for (version, mac), count in expected.items():
            with self.subTest(version=version, mac=mac):
                folder = self.build(version, mac)

                self.check(folder, version, mac)

                self.assertEqual(len(list(folder.iterdir())), count)

    def test_refuses_a_release_built_for_the_other_mac_decision(self):
        cases = {
            (MANIFEST.MAC_INCLUDED, MANIFEST.MAC_ABSENT): "which the Mac decision absent does not offer",
            (MANIFEST.MAC_ABSENT, MANIFEST.MAC_INCLUDED): "the release lacks Code-Goblins_2.0.0_aarch64.app.tar.gz",
        }
        for (built, told), message in cases.items():
            with self.subTest(built=built, told=told):
                folder = self.build("2.0.0", built)

                with self.assertRaisesRegex(ValueError, message):
                    self.check(folder, "2.0.0", told)

    def test_refuses_any_mac_entry_when_the_mac_is_absent(self):
        def add_file(name):
            return lambda folder: (folder / name).write_bytes(b"fixture disk image")

        def list_in_checksums(folder):
            with (folder / "SHA256SUMS").open("ab") as stream:
                stream.write(f"{'0' * 64}  Code-Goblins_2.0.0_aarch64.app.tar.gz\n".encode("ascii"))

        def offer_in_manifest(folder):
            manifest = json.loads((folder / "latest.json").read_text(encoding="utf-8"))
            manifest["platforms"]["darwin-aarch64"] = manifest["platforms"]["linux-x86_64"]
            (folder / "latest.json").write_bytes(json.dumps(manifest).encode("utf-8"))

        cases = {
            "a disk image": (add_file("Code-Goblins_2.0.0_aarch64.dmg"), "the release holds Code-Goblins_2.0.0_aarch64.dmg"),
            "an unchanging-name disk image": (add_file("Code-Goblins_aarch64.dmg"), "the release holds Code-Goblins_aarch64.dmg"),
            "an update bundle": (add_file("Code-Goblins_2.0.0_aarch64.app.tar.gz"), "the release holds Code-Goblins_2.0.0_aarch64.app.tar.gz"),
            "a SHA256SUMS line": (list_in_checksums, "SHA256SUMS lists Code-Goblins_2.0.0_aarch64.app.tar.gz"),
            "an update manifest entry": (offer_in_manifest, "latest.json offers darwin-aarch64"),
        }
        for label, (change, message) in cases.items():
            with self.subTest(label):
                folder = self.build("2.0.0", MANIFEST.MAC_ABSENT)
                change(folder)

                with self.assertRaisesRegex(ValueError, message):
                    self.check(folder, "2.0.0", MANIFEST.MAC_ABSENT)

    def test_refuses_a_missing_mac_entry_when_the_mac_is_included(self):
        def remove_file(name):
            return lambda folder: (folder / name).unlink()

        def unlist_from_checksums(folder):
            lines = (folder / "SHA256SUMS").read_bytes().decode("ascii").splitlines(keepends=True)
            kept = [line for line in lines if not line.endswith("  Code-Goblins_aarch64.dmg\n")]
            (folder / "SHA256SUMS").write_bytes("".join(kept).encode("ascii"))

        def withdraw_from_manifest(folder):
            manifest = json.loads((folder / "latest.json").read_text(encoding="utf-8"))
            del manifest["platforms"]["darwin-aarch64-app"]
            (folder / "latest.json").write_bytes(json.dumps(manifest).encode("utf-8"))

        cases = {
            "the disk image": (remove_file("Code-Goblins_2.0.0_aarch64.dmg"), "the release lacks Code-Goblins_2.0.0_aarch64.dmg"),
            "the update signature": (remove_file("Code-Goblins_2.0.0_aarch64.app.tar.gz.sig"), "the release lacks Code-Goblins_2.0.0_aarch64.app.tar.gz.sig"),
            "a SHA256SUMS line": (unlist_from_checksums, "SHA256SUMS does not list Code-Goblins_aarch64.dmg"),
            "an update manifest entry": (withdraw_from_manifest, "latest.json does not offer exactly the signed update bundles"),
        }
        for label, (change, message) in cases.items():
            with self.subTest(label):
                folder = self.build("2.0.0", MANIFEST.MAC_INCLUDED)
                change(folder)

                with self.assertRaisesRegex(ValueError, message):
                    self.check(folder, "2.0.0", MANIFEST.MAC_INCLUDED)

    def test_refuses_checksums_or_entries_that_do_not_describe_the_files(self):
        def rewrite_checksums(edit):
            def change(folder):
                text = (folder / "SHA256SUMS").read_bytes().decode("ascii")
                (folder / "SHA256SUMS").write_bytes(edit(text).encode("ascii"))
            return change

        def last_line_twice(text):
            return text + text.splitlines(keepends=True)[-1]

        def one_space(text):
            return text.replace("  latest.json", " latest.json")

        def other_copy(text):
            line = next(line for line in text.splitlines() if line.endswith("  Code-Goblins_x64.msi"))
            return text.replace(line, f"{'0' * 64}  Code-Goblins_x64.msi")

        def other_signature(folder):
            manifest = json.loads((folder / "latest.json").read_text(encoding="utf-8"))
            manifest["platforms"]["linux-x86_64"]["signature"] = "another signature"
            (folder / "latest.json").write_bytes(json.dumps(manifest).encode("utf-8"))

        cases = {
            "a file listed twice": (rewrite_checksums(last_line_twice), "lists Code-Goblins_x64.msi twice"),
            "a malformed line": (rewrite_checksums(one_space), "a line that is not a SHA-256"),
            "a copy listed with another SHA-256": (rewrite_checksums(other_copy), "Code-Goblins_x64.msi with the SHA-256 of Code-Goblins_2.0.0_x64.msi"),
            "no final line break": (rewrite_checksums(str.rstrip), "does not end with a line break"),
            "an entry with another signature": (other_signature, "does not offer exactly the signed update bundles"),
        }
        for label, (change, message) in cases.items():
            with self.subTest(label):
                folder = self.build("2.0.0", MANIFEST.MAC_ABSENT)
                change(folder)

                with self.assertRaisesRegex(ValueError, message):
                    self.check(folder, "2.0.0", MANIFEST.MAC_ABSENT)

    def test_refuses_a_release_file_that_is_not_a_regular_file(self):
        def folder_in_place(folder):
            path = folder / "Code-Goblins_amd64.deb"
            path.unlink()
            path.mkdir()

        def link_in_place(folder):
            path = folder / "Code-Goblins_amd64.deb"
            path.unlink()
            path.symlink_to(folder / "Code-Goblins_2.0.0_amd64.deb")

        for label, change in {"a folder": folder_in_place, "a symbolic link to the original": link_in_place}.items():
            with self.subTest(label):
                folder = self.build("2.0.0", MANIFEST.MAC_ABSENT)
                try:
                    change(folder)
                except OSError:
                    self.skipTest("this system does not let the test make a symbolic link")

                with self.assertRaisesRegex(ValueError, "holds Code-Goblins_amd64.deb, which must each be a regular file"):
                    self.check(folder, "2.0.0", MANIFEST.MAC_ABSENT)

    def test_refuses_a_manifest_with_another_set_of_top_level_keys(self):
        def add_key(manifest):
            manifest["url"] = "https://example.com/elsewhere"

        def remove_key(manifest):
            del manifest["notes"]

        cases = {
            "an added key": (add_key, "has the top-level keys notes, platforms, pub_date, url, version"),
            "a removed key": (remove_key, "has the top-level keys platforms, pub_date, version"),
        }
        for label, (change, message) in cases.items():
            with self.subTest(label):
                folder = self.build("2.0.0", MANIFEST.MAC_ABSENT)
                manifest = json.loads((folder / "latest.json").read_text(encoding="utf-8"))
                change(manifest)
                (folder / "latest.json").write_bytes(json.dumps(manifest).encode("utf-8"))

                with self.assertRaisesRegex(ValueError, message):
                    self.check(folder, "2.0.0", MANIFEST.MAC_ABSENT)

    def test_refuses_notes_for_another_release_and_a_publication_date_that_is_not_a_date(self):
        cases = {
            "notes for another tag": ("notes", f"https://github.com/{REPOSITORY}/releases/tag/v1.9.0", "not this release's own address"),
            "notes for another repository": (
                "notes", "https://github.com/other/code-goblins/releases/tag/v2.0.0", "not this release's own address"),
            "a date in words": ("pub_date", "yesterday", "pub_date that is not a date and time"),
            "a date without its time": ("pub_date", "2026-12-08", "pub_date that is not a date and time"),
            "a date as a number": ("pub_date", 1765195200, "pub_date that is not a date and time"),
        }
        for label, (key, value, message) in cases.items():
            with self.subTest(label):
                folder = self.build("2.0.0", MANIFEST.MAC_ABSENT)
                manifest = json.loads((folder / "latest.json").read_text(encoding="utf-8"))
                manifest[key] = value
                (folder / "latest.json").write_bytes(json.dumps(manifest).encode("utf-8"))

                with self.assertRaisesRegex(ValueError, message):
                    self.check(folder, "2.0.0", MANIFEST.MAC_ABSENT)

    def test_refuses_a_pre_release_without_the_mac(self):
        folder = self.build("2.0.0", MANIFEST.MAC_ABSENT)

        with self.assertRaisesRegex(ValueError, "a pre-release always carries the Mac app"):
            self.check(folder, "2.0.0-1", MANIFEST.MAC_ABSENT)

    def test_command_checks_the_release_and_refuses_with_exit_status_two(self):
        folder = self.build("2.0.0", MANIFEST.MAC_ABSENT)
        arguments = ["check", "--folder", str(folder), "--version", "2.0.0", "--tag", "v2.0.0", "--repository", REPOSITORY]
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            MANIFEST.main(arguments + ["--mac", MANIFEST.MAC_ABSENT])
        self.assertIn("absent", output.getvalue())

        errors = io.StringIO()
        with contextlib.redirect_stderr(errors), self.assertRaises(SystemExit) as raised:
            MANIFEST.main(arguments + ["--mac", MANIFEST.MAC_INCLUDED])
        self.assertEqual(raised.exception.code, 2)
        self.assertIn("Release refused: the release lacks", errors.getvalue())


if __name__ == "__main__":
    unittest.main()
