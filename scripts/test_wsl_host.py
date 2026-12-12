import os
import shutil
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

HOST = Path(__file__).resolve().parent.parent / "apps/desktop/src-tauri/src/wsl-host.sh"
COMMIT = "6c6d6630a4cbdb1aecd680aa29def841a7906627"
ARCHIVE = f"code-goblins-v2-dev-linux-x86_64-{COMMIT[:12]}.tar.gz"
INSTALLER = """import json, sys
arguments = sys.argv[1:]
action = arguments[arguments.index("--root") + 2]
print(json.dumps({"action": action}))
"""


@unittest.skipUnless(shutil.which("sh") and os.name == "posix", "the host script runs in Ubuntu")
class InstallTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.home = Path(directory.name, "home")
        self.resources = Path(directory.name, "resources")
        tools = Path(directory.name, "tools")
        for folder in (self.home, self.resources, tools):
            folder.mkdir()
        (self.resources / "install-development.py").write_text(INSTALLER, encoding="utf-8")
        (self.resources / "release-manifest.py").write_text("new\n", encoding="utf-8")
        for name in (ARCHIVE, "manifest.json", "manifest.sig", "release-key.pem"):
            (self.resources / name).write_text(name, encoding="utf-8")
        for name in ("install-development.py", "release-manifest.py"):
            (self.resources / name).chmod(stat.S_IRUSR | stat.S_IXUSR)
        wslpath = tools / "wslpath"
        wslpath.write_text('#!/bin/sh\nprintf "%s\\n" "$2"\n', encoding="utf-8")
        wslpath.chmod(stat.S_IRWXU)
        self.path = f"{tools}:{os.environ['PATH']}"
        self.installer = self.home / ".local/share/code-goblins-v2/installer"

    def install(self):
        preamble = "".join(f"{name}='{value}'\n" for name, value in (
            ("ACTION", "install"), ("ROOT_REL", ".local/share/code-goblins-v2"),
            ("STATE_REL", ".local/state/goblins-v2"), ("HERDR_VERSION", "0.1.23"),
            ("RESOURCES", self.resources), ("COMMIT", COMMIT), ("ARCHIVE", ARCHIVE)))
        return subprocess.run(["sh"], input=preamble + HOST.read_text(encoding="utf-8"), capture_output=True,
                              text=True, env={"HOME": str(self.home), "PATH": self.path}, timeout=60)

    def test_a_first_install_copies_the_install_scripts_and_selects_the_engine(self):
        ran = self.install()

        self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)
        self.assertIn(f"selected={COMMIT}", ran.stdout)
        self.assertEqual((self.installer / "release-manifest.py").read_text(encoding="utf-8"), "new\n")

    def test_an_upgrade_replaces_the_read_only_scripts_an_earlier_install_left(self):
        self.installer.mkdir(parents=True)
        for name in ("install-development.py", "release-manifest.py"):
            (self.installer / name).write_text("old\n", encoding="utf-8")
            (self.installer / name).chmod(stat.S_IRUSR | stat.S_IXUSR)

        ran = self.install()

        self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)
        self.assertNotIn("error=", ran.stdout)
        self.assertIn(f"selected={COMMIT}", ran.stdout)
        self.assertEqual((self.installer / "release-manifest.py").read_text(encoding="utf-8"), "new\n")


if __name__ == "__main__":
    unittest.main()
