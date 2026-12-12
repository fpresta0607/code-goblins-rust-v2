import importlib.util
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("check_linux_package", Path(__file__).with_name("check-linux-package.py"))
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)

VERIFIED = b"#!/bin/sh\necho herdr-core 0.1.23\n"
ROOT = Path(__file__).resolve().parent.parent
PACKAGING_WORKFLOWS = (".github/workflows/native-desktop.yml", ".github/workflows/release.yml")


@unittest.skipUnless(shutil.which("dpkg-deb"), "dpkg-deb builds and reads the fixture packages")
class CheckLinuxPackageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.herdr = self.root / "verified-herdr-core"
        self.herdr.write_bytes(VERIFIED)
        self.config = self.root / "tauri.conf.json"
        self.config.write_text(json.dumps({"bundle": {"linux": {"deb": {"depends": ["git", "bubblewrap", "passt"]}}}}))

    def package(self, depends, carried):
        tree = self.root / "tree"
        shutil.rmtree(tree, ignore_errors=True)
        (tree / "DEBIAN").mkdir(parents=True)
        (tree / "DEBIAN/control").write_text(
            "Package: code-goblins\nVersion: 2.0.0\nArchitecture: amd64\nMaintainer: Fixture <fixture@example.invalid>\n"
            f"Depends: {depends}\nDescription: fixture\n")
        runtime = tree / "usr/lib/Code Goblins/runtime"
        for name, (content, mode) in carried.items():
            path = runtime / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
            os.chmod(path, mode)
        package = self.root / "code-goblins.deb"
        subprocess.run(["dpkg-deb", "--root-owner-group", "--build", str(tree), str(package)],
                       check=True, capture_output=True)
        return package

    def complete(self, **changed):
        carried = {
            "goblinsd": (b"engine", 0o755),
            "herdr-core": (VERIFIED, 0o755),
            "web/index.html": (b"<!doctype html>", 0o644),
        }
        carried.update(changed)
        return {name: value for name, value in carried.items() if value is not None}

    def test_a_package_with_the_verified_herdr_core_and_every_dependency_passes(self):
        package = self.package("libc6 (>= 2.35), git, bubblewrap | bwrap-alt, passt", self.complete())

        self.assertEqual(CHECK.problems(package, self.herdr, self.config), [])

    def test_each_missing_or_wrong_part_is_named(self):
        cases = [
            ("git, passt", self.complete(), ["Depends does not name bubblewrap"]),
            ("git, bubblewrap, passt", self.complete(**{"herdr-core": None}),
             ["the package does not carry herdr-core"]),
            ("git, bubblewrap, passt", self.complete(**{"herdr-core": (b"another build", 0o755)}),
             ["the package carries a Herdr Core other than the verified one"]),
            ("git, bubblewrap, passt", self.complete(**{"herdr-core": (VERIFIED, 0o644)}),
             ["herdr-core is not executable in the package"]),
            ("git, bubblewrap, passt", self.complete(goblinsd=None), ["the package does not carry goblinsd"]),
        ]
        for depends, carried, expected in cases:
            with self.subTest(expected=expected):
                package = self.package(depends, carried)

                self.assertEqual(CHECK.problems(package, self.herdr, self.config), expected)

    def test_a_package_whose_paths_carry_no_leading_dot_as_tauri_writes_them_passes(self):
        def archive(entries):
            data = io.BytesIO()
            with tarfile.open(fileobj=data, mode="w:gz") as tar:
                for name, content, mode in entries:
                    info = tarfile.TarInfo(name)
                    info.size, info.mode = len(content), mode
                    tar.addfile(info, io.BytesIO(content))
            return data.getvalue()

        control = archive([("control", b"Package: code-goblins\nVersion: 2.0.0\nArchitecture: amd64\n"
                                       b"Maintainer: Fixture <fixture@example.invalid>\n"
                                       b"Depends: git, bubblewrap, passt\nDescription: fixture\n", 0o644)])
        runtime = "usr/lib/Code Goblins/runtime/"
        data = archive([(runtime + name, content, mode) for name, (content, mode) in self.complete().items()])
        package = self.root / "tauri.deb"
        with package.open("wb") as deb:
            deb.write(b"!<arch>\n")
            for name, body in (("debian-binary", b"2.0\n"), ("control.tar.gz", control), ("data.tar.gz", data)):
                deb.write(f"{name:<16}{0:<12}{0:<6}{0:<6}{0o100644:<8o}{len(body):<10}`\n".encode())
                deb.write(body + (b"\n" if len(body) % 2 else b""))

        self.assertEqual(CHECK.problems(package, self.herdr, self.config), [])

    def test_the_release_config_makes_the_package_depend_on_what_the_engine_runs(self):
        self.assertEqual(set(CHECK.required()), {"git", "bubblewrap", "passt", "xvfb", "libasound2t64 | libasound2"})

    def test_browser_audio_dependency_keeps_the_native_and_time64_package_names(self):
        self.config.write_text(json.dumps({"bundle": {"linux": {"deb": {"depends": ["libasound2t64 | libasound2"]}}}}))
        package = self.package("libasound2t64 | libasound2", self.complete())
        self.assertEqual(CHECK.problems(package, self.herdr, self.config), [])
        for broken in ("libasound2", "libasound2t64, libasound2"):
            with self.subTest(broken=broken):
                package = self.package(broken, self.complete())
                self.assertEqual(CHECK.problems(package, self.herdr, self.config),
                                 ["Depends does not name libasound2t64 | libasound2"])


class PinnedHerdrCoreTests(unittest.TestCase):
    def test_every_workflow_that_packages_herdr_core_fetches_the_version_the_engine_pins(self):
        engine = (ROOT / "crates/goblins-core/src/herdr.rs").read_text(encoding="utf-8")
        pinned = re.search(r'pub const PINNED_VERSION: &str = "([^"]+)";', engine).group(1)
        fetched = set()
        for workflow in PACKAGING_WORKFLOWS:
            with self.subTest(workflow=workflow):
                text = (ROOT / workflow).read_text(encoding="utf-8")
                url = re.search(r"^  HERDR_URL: (\S+)$", text, re.M).group(1)
                sha = re.search(r"^  HERDR_SHA256: ([0-9a-f]{64})$", text, re.M).group(1)
                self.assertEqual(url, f"https://releases.herdr.dev/core/{pinned}/herdr-core-linux-x86_64.tar.gz")
                self.assertRegex(text, r'"\$HERDR_SHA256"[^\n|]*\| sha256sum --check --strict')
                fetched.add((url, sha))
        self.assertEqual(len(fetched), 1)


if __name__ == "__main__":
    unittest.main()
