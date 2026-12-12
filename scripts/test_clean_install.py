import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

SCRIPT = Path(__file__).with_name("clean-install.py")
SPEC = importlib.util.spec_from_file_location("clean_install", SCRIPT)
DRIVER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(DRIVER)


class CleanInstallTests(unittest.TestCase):
    def test_prior_installations_prevent_clean_machine_claims(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(DRIVER.shutil, "which") as which, \
                patch.object(DRIVER, "run") as run:
            home = Path(directory)
            with patch.object(DRIVER, "RUNTIME", home / "package/runtime"):
                which.return_value = None
                run.return_value = "base-files"
                DRIVER.assert_absent(home)
                which.side_effect = lambda name: name == "herdr-core"
                with self.assertRaisesRegex(ValueError, "program"):
                    DRIVER.assert_absent(home)
                which.side_effect = None
                run.return_value = "base-files\ncode-goblins"
                with self.assertRaisesRegex(ValueError, "packaged"):
                    DRIVER.assert_absent(home)
                (home / ".local/state/goblins-v2").mkdir(parents=True)
                with self.assertRaisesRegex(ValueError, "previous installation"):
                    DRIVER.assert_absent(home)

    def test_missing_or_wrong_browser_fails_after_the_candidate_gains_a_pin(self):
        dependencies = [{"id": name, "found": True} for name in ("git", "node", "npm", "xvfb", "bubblewrap", "pasta")]
        browser = {"id": "browser", "found": False, "version": None}
        dependencies.extend([browser, {"id": "herdr_core", "is_current": True}])
        with patch.object(DRIVER, "cli", side_effect=lambda _: json.dumps({"dependencies": dependencies})), \
                patch.object(DRIVER, "run", return_value="Chrome 1.2.3.4") as run:
            DRIVER.setup("unavailable")
            with self.assertRaisesRegex(ValueError, "browser missing"):
                DRIVER.setup("1.2.3.4")
            browser.update(found=True, version="1.2.3.4")
            DRIVER.setup("1.2.3.4")
            for wrong in ("Chrome 1.2.3.5", "Chrome 1.2.3.40"):
                run.return_value = wrong
                with self.assertRaisesRegex(ValueError, "browser version mismatch"):
                    DRIVER.setup("1.2.3.4")
            dependencies[-1]["is_current"] = False
            with self.assertRaisesRegex(ValueError, "packaged Herdr"):
                DRIVER.setup("unavailable")

    def test_desktop_services_cannot_write_into_the_measurement_stream(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(DRIVER.subprocess, "run") as start:
            home = Path(directory)
            (home / "checks").write_text("desktop\nmachine\n")
            with patch("sys.stdout") as output:
                DRIVER.run_desktop(home, "unavailable")
            self.assertEqual(start.call_args.kwargs["stdout"], subprocess.DEVNULL)
            output.write.assert_called_once_with("desktop\nmachine\n")

    @unittest.skipUnless(sys.platform == "win32", "Windows PowerShell")
    def test_windows_requires_an_unambiguous_wsl2_registration_and_trusted_publisher(self):
        script = r"""
. ./scripts/clean-windows.ps1 Bootstrap Install demo ('f'*64) ('a'*40) Fixture
$utf16 = [string]::Join([char]0, ('* Ubuntu-24.04 Running 2').ToCharArray())
if ((Select-CleanUbuntu @('NAME STATE VERSION', $utf16)) -cne 'Ubuntu-24.04') { throw 'Invalid distribution' }
if ((Select-CleanUbuntu @('Ubuntu Angehalten 2')) -cne 'Ubuntu') { throw 'Invalid translated row' }
foreach ($row in @('', 'Ubuntu Running 1', 'Ubuntu Running 3', 'Debian Running 2', 'Ubuntu 2')) {
    try { Select-CleanUbuntu @($row) } catch { continue }
    throw 'Accepted invalid distribution'
}
try { Select-CleanUbuntu @('Ubuntu Running 2', 'Ubuntu-24.04 Running 2'); exit 1 } catch {}
function Get-AuthenticodeSignature([string]$LiteralPath) {
    $signer = [pscustomobject]@{}
    $signer | Add-Member ScriptMethod GetNameInfo { $issuer }
    [pscustomobject]@{Status=$status; TimeStamperCertificate=$timestamp; SignerCertificate=$signer}
}
$issuer = 'Fixture'
$status = 'Valid'
$timestamp = $true
Assert-CandidateSignature example
foreach ($case in @('wrong case', 'missing timestamp', 'invalid signature')) {
    $issuer = if ($case -eq 'wrong case') { 'fixture' } else { 'Fixture' }
    $timestamp = $case -ne 'missing timestamp'
    $status = if ($case -eq 'invalid signature') { 'Invalid' } else { 'Valid' }
    try { Assert-CandidateSignature example } catch { continue }
    throw 'Accepted untrusted installer'
}
exit 0
"""
        subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script], check=True,
                       cwd=SCRIPT.parent.parent)

    def test_webkit_section_text_identifies_the_setup_card_before_an_action(self):
        access = Mock()
        section = Mock(name="section")
        section.name = ""
        section.get_interfaces.return_value = ["Text"]
        section.queryText.return_value.getText.return_value = "This computer\ufffc"
        section.getState.return_value.contains.return_value = False
        button = Mock()
        button.name = "Install"
        button.getRole.return_value = access.ROLE_PUSH_BUTTON
        button.getState.return_value.contains.side_effect = lambda state: state == access.STATE_ENABLED
        section.__iter__ = Mock(return_value=iter([button]))
        button.__iter__ = Mock(return_value=iter([]))
        section.get_process_id.return_value = 22
        access.Registry.getDesktop.return_value = [section]
        process = Mock(pid=22)
        process.poll.return_value = None
        with patch.dict(sys.modules, {"pyatspi": access, "gi.repository": Mock()}):
            self.assertIs(DRIVER.card(process, "This computer", "Install"), button.queryAction.return_value)

    def test_close_delivers_the_shortcut_to_the_window_manager(self):
        process = Mock(pid=22)
        process.wait.return_value = 0
        with patch.object(DRIVER, "run") as run:
            DRIVER.close(process)
        run.assert_called_with("xdotool", "key", "alt+F4")
        process.wait.assert_called_once()

    def test_browser_is_optional_only_when_the_candidate_has_no_pin(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "install.rs"
            self.assertEqual(DRIVER.browser_pin(source), "unavailable")
            source.write_text('pub const PINNED_CHROMIUM: ChromiumRelease = ChromiumRelease {\n    version: "123.4.5.6",\n};')
            self.assertEqual(DRIVER.browser_pin(source), "123.4.5.6")
            for value in ("", 'version: "1.2.3.4"', 'PINNED_CHROMIUM: X = X { version: "unknown"'):
                with self.subTest(value=value), self.assertRaises(ValueError):
                    source.write_text(value)
                    DRIVER.browser_pin(source)

    def test_only_the_expected_package_for_this_checkout_can_run(self):
        values = ["code-goblins", "2.0.0-2", "amd64"]
        DRIVER.check_package(values, "2.0.0-2")
        for index, bad in enumerate(("other", "2.0.0", "arm64")):
            with self.subTest(index=index), self.assertRaises(ValueError):
                DRIVER.check_package(values[:index] + [bad] + values[index + 1:], "2.0.0-2")

    def test_requires_the_engine_to_use_the_installed_herdr(self):
        path = str(DRIVER.RUNTIME / "herdr-core")
        DRIVER.check_engine(["serve", "--hc", path])
        for arguments in ([], ["serve", path], ["serve", "--hc", "/other", path], ["--hc", path, "--hc", path]):
            with self.subTest(arguments=arguments), self.assertRaises(ValueError):
                DRIVER.check_engine(arguments)

    def test_only_an_ordered_complete_journey_and_numeric_versions_can_leave_the_guest(self):
        values = ["v18.19.1", "9.2.0", "0.1.23"]
        stages = list(DRIVER.STAGES)
        valid = stages + values
        self.assertEqual(DRIVER.measurements(valid)["herdr"], "0.1.23")
        for lines in ([], valid[1:], valid[:-1], valid + ["extra"], valid[::-1], stages + ["private"] + values[1:],
                      stages + values[:-1] + ["0.1.22"], stages + values[:-1] + ["0.1.23\nextra"]):
            with self.subTest(lines=lines), self.assertRaises(ValueError):
                DRIVER.measurements(lines)

    def test_retained_files_are_checked_by_digest(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "work"
            path.write_bytes(b"unlanded")
            digest = DRIVER.digest(path)
            DRIVER.check_digest(path, digest)
            path.write_bytes(b"replaced")
            with self.assertRaises(ValueError):
                DRIVER.check_digest(path, digest)
