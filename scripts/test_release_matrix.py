import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

from test_update_manifest import MANIFEST, REPOSITORY, Signer

ROOT = Path(__file__).resolve().parents[1]
CONFIG = Path("apps/desktop/src-tauri/tauri.conf.json")
RELEASE = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
PUBLISHER = "Fixture Company"
IDENTITY = f"Developer ID Application: {PUBLISHER} (ABCDE12345)"


def step(prefix, workflow=RELEASE):
    blocks = re.findall(r"^      - name: " + re.escape(prefix) + r"[^\n]*\n((?:        .*\n)+)", workflow, re.M)
    block, = blocks
    return textwrap.dedent(block.split("        run: |\n", 1)[1])


def shell(source, root, *, cwd=ROOT, **values):
    env = {"PATH": os.defpath, "HOME": str(root), "RUNNER_TEMP": str(root),
           "GITHUB_OUTPUT": str(root / "outputs"), "GITHUB_ENV": str(root / "environment"), **values}
    return subprocess.run(["bash", "-euo", "pipefail", "-c", source], cwd=cwd, env=env, capture_output=True, check=True)


def mac_decision(root, identity, preview, published, publisher=PUBLISHER):
    check = root / "signing-identity"
    check.mkdir(exist_ok=True)
    shutil.copyfile(ROOT / "scripts/signing-identity.py", check / "signing-identity.py")
    decision = step("Import the Developer ID certificate")
    decision = decision[decision.index('if ! signer="$(python3 -I '):]
    output = root / "outputs"
    output.write_text("")
    shell("hashes=(fixture)\n" + decision, root, identity=identity, SIGNING_PUBLISHER=publisher,
          PRERELEASE=str(preview).lower(), STABLE_MAC_PUBLISHED=str(published).lower())
    return dict(line.split("=", 1) for line in output.read_text().splitlines())


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def rehearse(candidate, root, commit, version, decision, expected):
    mac = decision["mac"]
    if mac == "included" and decision["signer"] != "company":
        raise ValueError("private Mac candidate cannot enter the public inventory")
    report = json.loads((candidate / "clean-linux.json").read_text())
    if report["commit"] != commit or report["version"] != version:
        raise ValueError("clean installation does not describe this candidate")
    expected = {**expected, "LINUX_SHA256": report["deb_sha256"]}
    inputs = {"LINUX": ("candidate.deb", "linux", "_amd64.deb"),
              "WINDOWS": (f"Code-Goblins_{version}_x64.msi", "windows", "_x64.msi"),
              "MACOS": ("update.tar.gz", "macos", "_aarch64.app.tar.gz"),
              "DISK_IMAGE": ("disk.dmg", "macos-disk-image", "_aarch64.dmg")}
    if {path.name for path in candidate.iterdir()} != {"clean-linux.json", *(source for source, _, _ in inputs.values())}:
        raise ValueError("unexpected candidate inventory")
    signer = Signer(root)
    signatures = root / "signatures"
    signatures.mkdir()
    values = {"VERSION": version, "RELEASE_TAG": f"v{version}", "MANIFEST": MANIFEST.manifest_name(version),
              "MAC": mac, "GITHUB_REPOSITORY": REPOSITORY, "MACOS_SIGNATURE_SHA256": ""}
    for platform, (source, folder, suffix) in inputs.items():
        original = candidate / source
        key = platform + "_SHA256"
        if not original.is_file() or original.is_symlink() or digest(original) != expected[key]:
            raise ValueError("candidate payload changed")
        if mac == "absent" and platform in ("MACOS", "DISK_IMAGE"):
            values[key] = ""
            continue
        values[key] = expected[key]
        target = root / folder / f"Code-Goblins_{version}{suffix}"
        target.parent.mkdir()
        shutil.copyfile(original, target)
        if platform != "DISK_IMAGE":
            signer.sign(target, f"timestamp:1\tfile:{target.name}\tversion:{version}")
            signature = target.with_name(target.name + ".sig").rename(signatures / (target.name + ".sig"))
            values[platform + "_SIGNATURE_SHA256"] = digest(signature)
    shell(step("Verify every update signature with"), root, TAURI_UPDATER_PUBLIC_KEY=signer.public, **values)
    if mac == "included":
        (root / "macos").rename(root / "macos-update")
    values["MANIFEST_SHA256"] = (root / "outputs").read_text().splitlines()[-1].split("=", 1)[1]
    shell(step("Gather the release files"), root, **values)
    shell(step("Check the release holds exactly"), root, **values)
    inventory = root / "release" / "SHA256SUMS"
    checksum = digest(inventory)
    shell(step("Require the release files to be exactly"), root, SUMS_SHA256=checksum, **values)
    return {"commit": commit, "version": version, "mac": mac, "sha256sums": checksum,
            "files": {name: value for value, name in (line.split() for line in inventory.read_text().splitlines())},
            "qualification": "test signatures only, unsigned packages, MSI engine placeholders, no notarisation or publication"}


class ReleaseMatrixTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    @unittest.skipUnless(sys.platform == "win32" or shutil.which("pwsh"), "PowerShell")
    def test_windows_verification_requires_timestamp_publisher_and_intact_msi(self):
        signing = (ROOT / ".github/workflows/sign-windows-file.yml").read_text(encoding="utf-8")
        executable = step("Check the signature is valid", signing).split("& $env:SIGNTOOL verify", 1)[0]
        installer = step("Check the installer is the inspected one")
        fixture = """
$ErrorActionPreference = 'Stop'
$env:FILE = 'goblins-desktop.exe'
$env:VERSION = '2.0.0-2'
$env:SIGNING_PUBLISHER = 'Fixture Company'
$env:INSTALLER_SHA256 = (Get-FileHash -LiteralPath 'installer/Code-Goblins_2.0.0-2_x64.msi').Hash.ToLowerInvariant()
function Get-AuthenticodeSignature([string]$FilePath) {
    $signer = [pscustomobject]@{}
    $signer | Add-Member ScriptMethod GetNameInfo { $issuer }
    [pscustomobject]@{Status=$status; TimeStamperCertificate=$timestamp; SignerCertificate=$signer}
}
"""
        cases = """
foreach ($check in @($program, $installer)) {
    foreach ($case in @('good', 'wrong publisher', 'missing timestamp', 'invalid signature')) {
        $issuer = if ($case -eq 'wrong publisher') { 'Other' } else { 'Fixture Company' }
        $timestamp = $case -ne 'missing timestamp'
        $status = if ($case -eq 'invalid signature') { 'Invalid' } else { 'Valid' }
        try { & $check } catch { if ($case -eq 'good') { throw }; continue }
        if ($case -ne 'good') { throw 'Bad signature accepted' }
    }
}
$status = 'Valid'
Set-Content -LiteralPath 'installer/Code-Goblins_2.0.0-2_x64.msi' -Value changed
try { & $installer } catch { if ($_.Exception.Message -match 'has SHA-256') { exit 0 }; throw }
throw 'Changed MSI accepted'
"""
        (self.root / "installer").mkdir()
        (self.root / "installer/Code-Goblins_2.0.0-2_x64.msi").write_bytes(b"candidate")
        code = fixture + "\n$program = {\n" + executable + "\n}\n$installer = {\n" + installer + "\n}\n" + cases
        script = self.root / "verify.ps1"
        script.write_text(code)
        subprocess.run(["powershell.exe" if sys.platform == "win32" else "pwsh", "-NoProfile", "-NonInteractive",
                        "-File", script], check=True, cwd=self.root)

    @unittest.skipUnless(sys.platform == "linux", "Ubuntu")
    def test_release_gate_requires_the_tagged_version_on_main(self):
        repo = self.root / "repo"
        (repo / CONFIG).parent.mkdir(parents=True)
        (repo / CONFIG).write_text(json.dumps({"version": "2.0.0-2"}))
        shell("""git init -b main
git add .
git -c user.name=Fixture -c user.email=fixture@example.invalid commit -m fixture
git update-ref refs/remotes/origin/main HEAD
git tag v2.0.0-2
git tag v2.0.0
""", self.root, cwd=repo)
        gate = step("Read the version tag")
        shell(gate, self.root, cwd=repo, GITHUB_REF_TYPE="tag", RELEASE_TAG="v2.0.0-2")
        self.assertIn("msi_version=2.0.0.2", (self.root / "outputs").read_text())
        for kind, tag in (("branch", "main"), ("tag", "v2.0.0"), ("tag", "v2.0.0-65536")):
            with self.subTest(kind=kind, tag=tag), self.assertRaises(subprocess.CalledProcessError):
                shell(gate, self.root, cwd=repo, GITHUB_REF_TYPE=kind, RELEASE_TAG=tag)
        shell("git -c user.name=Fixture -c user.email=fixture@example.invalid commit --allow-empty -m outside\n"
              "git tag v2.0.0-3", self.root, cwd=repo)
        with self.assertRaises(subprocess.CalledProcessError) as error:
            shell(gate, self.root, cwd=repo, GITHUB_REF_TYPE="tag", RELEASE_TAG="v2.0.0-3")
        self.assertIn(b"main does not hold", error.exception.stdout)

    @unittest.skipUnless(sys.platform == "linux", "Ubuntu")
    def test_private_mac_is_preview_only_and_cannot_replace_a_stable_mac(self):
        individual = IDENTITY.replace(PUBLISHER, "Other Fixture")
        for identity, preview, prior, verdict in ((IDENTITY, True, False, "included"), (IDENTITY, False, True, "included"),
                                                   (individual, False, False, "absent"), (individual, True, True, "included")):
            with self.subTest(preview=preview, prior=prior):
                result = mac_decision(self.root, identity, preview, prior)
                self.assertEqual(result["mac"], verdict)
                if identity == individual and preview:
                    with self.assertRaisesRegex(ValueError, "private Mac"):
                        rehearse(None, self.root, "", "", result, {})
        for identity, publisher in ((individual, PUBLISHER), (IDENTITY, ""), ("invalid", PUBLISHER)):
            with self.assertRaises(subprocess.CalledProcessError):
                mac_decision(self.root, identity, False, True, publisher)

    @unittest.skipUnless(sys.platform == "linux", "Ubuntu")
    def test_apple_verification_rejects_missing_timestamp_wrong_leaf_and_failed_notarisation(self):
        verify = step("Sign the engine with no entitlements")
        checks = verify[verify.index('for code in "$engine"'):]
        responses = 'app=app; engine=engine; codesign() { printf "%s\\n" "$VERDICT"; }\n'
        valid = "Authority=" + IDENTITY + "\nTimestamp=1\n(runtime)"
        for response in (valid, valid.replace(IDENTITY, "Other"), valid.replace("Timestamp=1", ""), valid.replace("(runtime)", "")):
            with self.subTest(response=response):
                if response == valid:
                    shell(responses + checks, self.root, VERDICT=response, SIGNING_IDENTITY=IDENTITY)
                else:
                    with self.assertRaises(subprocess.CalledProcessError):
                        shell(responses + checks, self.root, VERDICT=response, SIGNING_IDENTITY=IDENTITY)
        apple = step("Notarise and staple")
        functions = apple[apple.index("answer()"):apple.index('work="$RUNNER_TEMP/macos"')]
        fixture = """private="$RUNNER_TEMP"
notary=()
xcrun() { printf '%s' "$ANSWER"; }
spctl() { echo "$SOURCE"; }
"""
        for status, source in (("Accepted", "Notarized Developer ID"), ("Invalid", "Notarized Developer ID"),
                               ("Accepted", "Developer ID")):
            script = fixture + functions + "notarise fixture\ngatekeeper fixture\n"
            values = {"ANSWER": json.dumps({"status": status}), "SOURCE": "source=" + source}
            if status == "Accepted" and source == "Notarized Developer ID":
                shell(script, self.root, **values)
            else:
                with self.assertRaises(subprocess.CalledProcessError):
                    shell(script, self.root, **values)
        for target in ("app", "disk"):
            self.assertIn(f'xcrun stapler staple "${target}"\nxcrun stapler validate "${target}"', apple)

    @unittest.skipUnless(sys.platform == "linux", "Ubuntu")
    def test_real_inventory_steps_refuse_changed_payloads_and_aliases(self):
        for version, mac, count in (("2.0.0-2", "included", 11), ("2.0.0", "absent", 7)):
            with self.subTest(version=version):
                root = self.root / version
                candidate = root / "inputs"
                candidate.mkdir(parents=True)
                expected = {}
                for platform, name in (("WINDOWS", f"Code-Goblins_{version}_x64.msi"), ("MACOS", "update.tar.gz"),
                                       ("DISK_IMAGE", "disk.dmg"), ("LINUX", "candidate.deb")):
                    (candidate / name).write_bytes(name.encode())
                    expected[platform + "_SHA256"] = digest(candidate / name)
                report = {"commit": "a" * 40, "version": version, "deb_sha256": expected.pop("LINUX_SHA256")}
                (candidate / "clean-linux.json").write_text(json.dumps(report))
                decision = {"mac": mac, "signer": "company" if mac == "included" else "individual"}
                receipt = rehearse(candidate, root, report["commit"], version, decision, expected)
                self.assertEqual(len(receipt["files"]), count)
                self.assertEqual(receipt["files"]["Code-Goblins_amd64.deb"], report["deb_sha256"])
                (root / "release/Code-Goblins_amd64.deb").write_bytes(b"changed")
                with self.assertRaises(subprocess.CalledProcessError):
                    shell(step("Require the release files to be exactly"), root, SUMS_SHA256=receipt["sha256sums"], MAC=mac)
                (candidate / "candidate.deb").write_bytes(b"changed")
                with tempfile.TemporaryDirectory() as fresh, self.assertRaisesRegex(ValueError, "payload changed"):
                    rehearse(candidate, Path(fresh), report["commit"], version, decision, expected)


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--rehearse":
        if os.environ.get("GITHUB_REF") != "refs/heads/main" or os.environ.get("GITHUB_REF_PROTECTED") != "true":
            sys.exit("Only protected main can rehearse candidate payloads.")
        config = json.loads((ROOT / CONFIG).read_text())
        if config["productName"] != "Code Goblins" or config["identifier"] != "com.codegoblins.desktop":
            sys.exit("Unexpected product identity.")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            decision = mac_decision(root, IDENTITY, "-" in config["version"], False)
            expected = {key: os.environ[key] for key in ("WINDOWS_SHA256", "DISK_IMAGE_SHA256", "MACOS_SHA256")}
            receipt = rehearse(Path(sys.argv[2]), root, os.environ["CANDIDATE_SHA"], config["version"], decision, expected)
            Path(sys.argv[3]).write_text(json.dumps(receipt, indent=2) + "\n")
    else:
        unittest.main()
