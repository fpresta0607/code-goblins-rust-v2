import contextlib
import importlib.util
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPT = Path(__file__).with_name("clean-install.py")
SPEC = importlib.util.spec_from_file_location("clean_install", SCRIPT)
DRIVER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(DRIVER)


class UninstallJourneyTests(unittest.TestCase):
    def test_deb_reinstall_requires_the_identical_package_and_preserved_work_and_backup(self):
        for damaged in (None, "work", "backup", "package"):
            with self.subTest(damaged=damaged), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                for name in ("work", "backup", "package"):
                    (root / name).write_text(name)
                retained = {path: DRIVER.digest(path) for path in [root / "work", root / "backup"]}
                package = root / "package"
                digest = DRIVER.digest(package)
                operations = []

                def run(*command):
                    if command[0] == "apt-get":
                        operations.append(command[1])
                        if damaged and command[1] == "remove":
                            (root / damaged).write_text("changed")
                    if command[0] == "runuser":
                        return "M work"
                    if command[0] == "dpkg-query":
                        return "install ok installed 2"

                expected = self.assertRaisesRegex(ValueError, "digest") if damaged else contextlib.nullcontext()
                with patch.object(DRIVER, "run", run), patch.object(DRIVER, "RUNTIME", root / "absent"), \
                        patch.object(DRIVER.shutil, "which", return_value=None), \
                        contextlib.redirect_stdout(io.StringIO()), expected:
                    DRIVER.reinstall(package, digest, "2", root, retained)
                self.assertEqual(operations, ["remove"] if damaged else ["remove", "install"])

    def test_uninstall_backup_rejects_changed_missing_duplicate_and_outside_files(self):
        for damage in (None, "changed", "missing", "duplicate", "outside"):
            with self.subTest(damage=damage), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                backup = root / "backup"
                backup.mkdir()
                files = []
                for name in ("installation.json", "state.sqlite3"):
                    path = backup / name
                    path.write_bytes(b"test")
                    files.append({"path": name, "sha256": DRIVER.digest(path), "bytes": 4})
                if damage == "changed":
                    path.write_bytes(b"edit")
                elif damage == "missing":
                    files.pop()
                elif damage == "duplicate":
                    files.append(files[0])
                elif damage == "outside":
                    (root / "elsewhere").write_bytes(b"test")
                    files.append(dict(files[0], path="../elsewhere"))
                (backup / "manifest.json").write_text(json.dumps({"files": files}))
                with self.assertRaises(ValueError) if damage else contextlib.nullcontext():
                    DRIVER.check_backup(backup)

    @unittest.skipUnless(sys.platform == "win32", "Windows PowerShell")
    def test_msi_reinstall_rechecks_signature_and_retained_data_and_stops_on_failure(self):
        script = r"""
. ./scripts/clean-windows.ps1 Bootstrap Remove demo ('f'*64) ('a'*40) Fixture
$program = 'fixture.exe'
function Invoke-CleanMsi($operation) {
    $script:calls += $operation
    $script:installed = $operation -eq '/i'
    if ($operation -eq $failure) { return 3010 }
    return 0
}
function Test-Path($LiteralPath) { return $script:installed }
function Assert-CandidateSignature($Path) {
    $script:calls += 'signature'
    if ($failure -eq 'signature') { throw 'wrong signature' }
}
function Invoke-CleanUbuntu($action) {
    $script:calls += $action
    if ($failure -eq $action) { return 'changed' }
    return 'retained'
}
foreach ($failure in @('', '/x', 'After', '/i', 'signature', 'Reinstalled')) {
    $script:calls = @()
    $script:installed = $true
    $failed = $false
    try { Test-CleanReinstall retained } catch { $failed = $true }
    if ($failed -ne [bool]$failure) { exit 1 }
    if (!$failure -and ($script:calls -join ',') -ne '/x,After,/i,signature,Reinstalled') { exit 2 }
    if ($failure -and $script:calls[-1] -ne $failure) { exit 3 }
}
exit 0
"""
        subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script],
                       check=True, cwd=SCRIPT.parent.parent)
