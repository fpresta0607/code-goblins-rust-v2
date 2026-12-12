import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FEATURE = "test-support"
SEAMS = (
    ("crates/goblins-core/src/browser.rs", "pub fn with_source("),
    ("crates/goblins-core/src/browser.rs", "pub fn install_gate("),
    ("crates/goblinsd/src/application.rs", "pub async fn open_with_browser("),
)


def manifest(crate):
    return tomllib.loads((ROOT / "crates" / crate / "Cargo.toml").read_text(encoding="utf-8"))


class TestSeams(unittest.TestCase):
    def test_only_linux_compiles_the_browser_sandbox_and_relay(self):
        source = (ROOT / "crates/goblins-core/src/browser.rs").read_text(encoding="utf-8")
        for module in ("relay", "sandbox", "seccomp"):
            with self.subTest(module=module):
                self.assertIn(f'#[cfg(target_os = "linux")]\nmod {module};', source, module)

    def test_each_test_seam_is_compiled_only_with_the_test_support_feature(self):
        for path, signature in SEAMS:
            lines = (ROOT / path).read_text(encoding="utf-8").splitlines()
            at = next(index for index, line in enumerate(lines) if signature in line)
            guard = lines[at - 1].strip()
            self.assertIn(f'feature = "{FEATURE}"', guard, f"{path}: {signature}")

    def test_production_builds_never_turn_the_feature_on(self):
        for crate in ("goblins-core", "goblinsd"):
            found = manifest(crate)
            self.assertNotIn(FEATURE, found["features"].get("default", []))
            for name, dependency in found["dependencies"].items():
                if isinstance(dependency, dict):
                    self.assertNotIn(FEATURE, dependency.get("features", []), f"{crate}: {name}")

    def test_the_engine_feature_carries_the_core_feature(self):
        self.assertEqual(manifest("goblinsd")["features"][FEATURE], [f"goblins-core/{FEATURE}"])


if __name__ == "__main__":
    unittest.main()
