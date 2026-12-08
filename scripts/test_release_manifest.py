import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("release_manifest", Path(__file__).with_name("release-manifest.py"))
RELEASE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(RELEASE)


class SignedArchiveTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        root = Path(self.temp.name)
        self.private = root / "private.pem"
        self.public = root / "public.pem"
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", str(self.private)], check=True, capture_output=True)
        self.private.chmod(0o600)
        subprocess.run(["openssl", "pkey", "-in", str(self.private), "-pubout", "-out", str(self.public)], check=True, capture_output=True)
        self.archive = root / "code-goblins-v2-dev-linux-x86_64-fixture.tar.gz"
        self.archive.write_bytes(b"fixture archive bytes; no executable or production release")
        self.manifest = root / "manifest.json"
        self.signature = root / "manifest.sig"
        self.commit = "a" * 40
        self.platform = "linux-x86_64"

    def sign(self):
        return RELEASE.sign(self.archive, self.commit, self.platform, self.private, self.manifest, self.signature)

    def verify(self, commit=None, platform=None, key=None):
        return RELEASE.verify(self.archive, commit or self.commit, platform or self.platform, key or self.public, self.manifest, self.signature)

    def test_signed_roundtrip_and_no_overwrite(self):
        result = self.sign()
        self.assertEqual(result, self.verify())
        self.assertEqual(len(self.signature.read_bytes()), 64)
        with self.assertRaises(ValueError):
            self.sign()

    def test_tampered_archive_is_refused(self):
        self.sign()
        self.archive.write_bytes(b"not the signed content")
        with self.assertRaisesRegex(ValueError, "integrity"):
            self.verify()

    def test_manifest_and_signature_tampering(self):
        self.sign()
        original = self.manifest.read_bytes()
        body = json.loads(original)
        body["source_commit"] = "b" * 40
        self.manifest.write_bytes(RELEASE.canonical(body))
        with self.assertRaises(ValueError):
            self.verify()
        self.manifest.write_bytes(original)
        sig = self.signature.read_bytes()
        self.signature.write_bytes(bytes([sig[0] ^ 1]) + sig[1:])
        with self.assertRaises(ValueError):
            self.verify()

    def test_wrong_commit_platform_or_public_key_is_refused(self):
        self.sign()
        with self.assertRaises(ValueError):
            self.verify(commit="b" * 40)
        with self.assertRaises(ValueError):
            self.verify(platform="darwin-arm64")
        other = self.public.with_name("other-private.pem")
        other_public = self.public.with_name("other-public.pem")
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", str(other)], check=True, capture_output=True)
        subprocess.run(["openssl", "pkey", "-in", str(other), "-pubout", "-out", str(other_public)], check=True, capture_output=True)
        with self.assertRaises(ValueError):
            self.verify(key=other_public)

    def test_public_private_key_is_refused(self):
        self.private.chmod(0o644)
        with self.assertRaisesRegex(ValueError, "private key"):
            self.sign()

    def test_manifest_written_without_the_key_verifies_once_openssl_signs_it(self):
        value = RELEASE.write_manifest(self.archive, self.commit, self.platform, self.manifest)
        subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", str(self.private), "-in", str(self.manifest),
                        "-out", str(self.signature)], check=True, capture_output=True)

        self.assertEqual(self.verify(), value)
        with self.assertRaisesRegex(ValueError, "overwrite"):
            RELEASE.write_manifest(self.archive, self.commit, self.platform, self.manifest)


if __name__ == "__main__":
    unittest.main()
