import hashlib
import importlib.util
import io
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("install_development", Path(__file__).with_name("install-development.py"))
INSTALL = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(INSTALL)


class InstallerTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.installs = self.root / "installs"
        self.private = self.root / "private.pem"
        self.public = self.root / "public.pem"
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", str(self.private)], check=True, capture_output=True)
        self.private.chmod(0o600)
        subprocess.run(["openssl", "pkey", "-in", str(self.private), "-pubout", "-out", str(self.public)], check=True, capture_output=True)

    def package(self, commit, extra=None, corrupt_inventory=False, *, engine=b"inert test bytes"):
        name = f"code-goblins-v2-dev-{INSTALL.host_platform()}-{commit[:12]}"
        archive = self.root / (name + ".tar.gz")
        manifest, signature = self.root / (name + ".json"), self.root / (name + ".sig")
        data = {"SOURCE_COMMIT": (commit + "\n").encode(), "QUALIFICATION.txt": b"fixture only", "bin/goblinsd": engine, "web/index.html": b"<html>fixture</html>", "README.md": b"readme", "LICENSE": b"MIT", "docs/empty.md": b""}
        inventory = "\n".join(f"{hashlib.sha256(content).hexdigest()}  {path}" for path, content in sorted(data.items())) + "\n"
        data["SHA256SUMS"] = (inventory if not corrupt_inventory else inventory.replace(hashlib.sha256(data["bin/goblinsd"]).hexdigest(), "0" * 64)).encode()
        with tarfile.open(archive, "w:gz") as tar:
            root = tarfile.TarInfo(name)
            root.type = tarfile.DIRTYPE
            tar.addfile(root)
            for path, content in data.items():
                info = tarfile.TarInfo(f"{name}/{path}")
                info.size = len(content)
                tar.addfile(info, io.BytesIO(content))
            if extra:
                extra(tar, name)
        INSTALL.RELEASE.sign(archive, commit, INSTALL.host_platform(), self.private, manifest, signature)
        return archive, commit, self.public, manifest, signature

    def test_signed_install_selection_update_and_rollback(self):
        a, b = "a" * 40, "b" * 40
        original = self.package(a)
        result = INSTALL.install(self.installs, *original)
        self.assertEqual(result["installed"], a)
        self.assertIsNone(result["selected"])
        initial = INSTALL.select(self.installs, a)
        self.assertEqual(initial["selected"], a)
        self.assertFalse(initial["engine_changed"])
        self.assertTrue(Path(initial["binary"]).stat().st_mode & 0o100)
        outside = self.root / "private-state"
        outside.write_bytes(b"preserve me")
        INSTALL.install(self.installs, *self.package(b))
        self.assertEqual(INSTALL.status(self.installs)["selected"], a)
        self.assertEqual(INSTALL.select(self.installs, b)["previous"], a)
        self.assertEqual(INSTALL.select(self.installs, rollback=True)["selected"], a)
        self.assertEqual(INSTALL.status(self.installs)["installed"], [a, b])
        self.assertEqual(outside.read_bytes(), b"preserve me")
        with self.assertRaisesRegex(ValueError, "already installed"):
            INSTALL.install(self.installs, *original)

    def test_launch_uses_verified_version_and_disjoint_private_state(self):
        commit = "d" * 40
        INSTALL.install(self.installs, *self.package(commit))
        state = self.root / "separate-state"
        hc = self.root / "hc"
        hc.write_bytes(b"fixture executable")
        hc.chmod(0o700)
        with self.assertRaisesRegex(ValueError, "select"):
            INSTALL.launch_args(self.installs, state, hc)
        INSTALL.select(self.installs, commit)
        argv = INSTALL.launch_args(self.installs, state, hc, 4729)
        version = self.installs / "versions" / commit
        self.assertEqual(argv, [
            str(version / "bin/goblinsd"), "--state-dir", str(state), "serve",
            "--hc", str(hc), "--ui-dist", str(version / "web"),
            "--listen", "127.0.0.1:4729", "--hc-session", "goblins-v2",
        ])
        self.assertFalse(state.exists())
        with self.assertRaisesRegex(ValueError, "disjoint"):
            INSTALL.launch_args(self.installs, self.installs / "state", hc)
        with self.assertRaisesRegex(ValueError, "Herdr"):
            INSTALL.launch_args(self.installs, state, self.root / "missing")
        with self.assertRaisesRegex(ValueError, "port"):
            INSTALL.launch_args(self.installs, state, hc, 65536)
        (version / "web/index.html").write_text("tampered")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            INSTALL.launch_args(self.installs, state, hc)

    def test_traversal_symlink_hardlink_and_duplicate_rejected(self):
        def add_bad(path, kind=tarfile.REGTYPE, link=""):
            def add(tar, name):
                info = tarfile.TarInfo(f"{name}/{path}")
                info.type, info.linkname = kind, link
                tar.addfile(info, io.BytesIO(b""))
            return add
        bad = [add_bad("../escaped"), add_bad("web/link", tarfile.SYMTYPE, "/tmp"), add_bad("web/link", tarfile.LNKTYPE, "bin/goblinsd"), add_bad("web/index.html"), add_bad("credentials.json")]
        for i, extra in enumerate(bad, 1):
            with self.subTest(i=i):
                commit = str(i) * 40
                with self.assertRaises(ValueError):
                    INSTALL.install(self.installs, *self.package(commit, extra=extra))
                self.assertFalse((self.installs / "versions" / commit).exists())
        self.assertFalse((self.installs / "escaped").exists())
        self.assertEqual(INSTALL.status(self.installs)["installed"], [])

    def test_signed_but_wrong_inventory_rejected(self):
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            INSTALL.install(self.installs, *self.package("c" * 40, corrupt_inventory=True))

    def test_tampered_package_and_installed_binary(self):
        a, b = "a" * 40, "b" * 40
        INSTALL.install(self.installs, *self.package(a))
        INSTALL.select(self.installs, a)
        pkg = self.package(b)
        pkg[0].write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError, "integrity"):
            INSTALL.install(self.installs, *pkg)
        self.assertEqual(INSTALL.status(self.installs)["selected"], a)
        (self.installs / "versions" / a / "bin/goblinsd").write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            INSTALL.select(self.installs, a)

    def test_no_previous_no_activation_and_private_root(self):
        with self.assertRaisesRegex(ValueError, "no valid"):
            INSTALL.select(self.installs, rollback=True)
        with self.assertRaisesRegex(ValueError, "not installed"):
            INSTALL.select(self.installs, "a" * 40)
        other = self.root / "public-install"
        other.mkdir(mode=0o755)
        with self.assertRaisesRegex(ValueError, "private"):
            INSTALL.status(other)
        link = self.root / "link"
        link.symlink_to(self.installs, target_is_directory=True)
        with self.assertRaises(ValueError):
            INSTALL.status(link)


    def test_packaging_script_puts_only_accepted_files_at_the_archive_root(self):
        script = Path(__file__).with_name("package-dev.sh").read_text(encoding="utf8")
        accepted = {"README.md", "LICENSE"}

        at_root = {name for line in script.splitlines() if line.startswith("cp ") and line.rstrip().endswith('"$TEMP/$NAME/"') for name in line.split()[1:-1]}

        self.assertEqual(at_root - accepted, set())

if __name__ == "__main__":
    unittest.main()
