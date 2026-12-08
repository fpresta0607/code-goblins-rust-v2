import base64
import datetime
import hashlib
import importlib.util
import json
import os
from pathlib import Path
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


class UpdateManifestTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.folder = self.root / "release"
        self.folder.mkdir()
        self.signer = Signer(self.root)

    def bundles(self, version):
        return [self.folder / f"Code-Goblins_{version}{suffix}" for suffix, _ in MANIFEST.PLATFORMS]

    def release(self, version, signer=None):
        for path in self.bundles(version):
            path.write_bytes(f"fixture bundle {path.name}".encode("utf-8"))
            (signer or self.signer).sign(path, f"timestamp:1\tfile:{path.name}\tversion:{version}")

    def write(self, version="2.0.0"):
        return MANIFEST.write(self.folder, version, f"v{version}", REPOSITORY, self.signer.public, NOW)

    def test_manifest_offers_each_bundle_under_both_updater_keys_on_its_channel(self):
        for version, channel in (("2.0.0", "latest.json"), ("2.0.0-1", "preview.json")):
            with self.subTest(version=version):
                for path in self.folder.iterdir():
                    path.unlink()
                self.release(version)

                target = self.write(version)

                self.assertEqual(target.name, channel)
                self.assertEqual(sorted(path.name for path in self.folder.glob("*.json")), [channel])
                manifest = json.loads(target.read_text(encoding="utf-8"))
                self.assertEqual(manifest["version"], version)
                self.assertEqual(manifest["pub_date"], "2026-12-08T12:00:00Z")
                self.assertEqual(manifest["notes"], f"https://github.com/{REPOSITORY}/releases/tag/v{version}")
                for (suffix, names), path in zip(MANIFEST.PLATFORMS, self.bundles(version)):
                    expected = {
                        "signature": path.with_name(path.name + ".sig").read_text(encoding="ascii").strip(),
                        "url": f"https://github.com/{REPOSITORY}/releases/download/v{version}/{path.name}",
                    }
                    for name in names:
                        self.assertEqual(manifest["platforms"][name], expected)
                self.assertEqual(len(manifest["platforms"]), 6)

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
                for path in self.folder.iterdir():
                    path.unlink()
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
                    MANIFEST.write(self.folder, version, tag, repository, key, NOW)

    def test_refuses_to_overwrite_a_manifest(self):
        self.release("2.0.0")
        self.write()

        with self.assertRaises(FileExistsError):
            self.write()


if __name__ == "__main__":
    unittest.main()
