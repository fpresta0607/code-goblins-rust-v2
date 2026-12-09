import re
import shutil
import subprocess
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("native-desktop-smoke-macos.sh")
EDIT_MENU_CHECK = re.compile(r"^check_edit_menu\(\) \{\n.*?^\}\n", re.M | re.S)
BASH = shutil.which("bash")
LISTED_MENU_BAR = "menu_bar_titles() { printf 'Apple\\nCode Goblins\\nEdit\\n'; }"
FULL_EDIT_MENU = ("menu_item_titles() { printf 'Undo\\nRedo\\nmissing value\\nCut\\nCopy\\nPaste\\n"
                  "Select All\\nmissing value\\nAutoFill\\n'; }")


def run_edit_menu_check(menu_bar: str, edit_menu: str) -> subprocess.CompletedProcess:
    source = SCRIPT.read_bytes().decode("utf-8").replace("\r\n", "\n")
    program = "\n".join([
        "set -euo pipefail",
        "say() { printf '%s\\n' \"$*\"; }",
        "fail() { printf 'FAILED: %s\\n' \"$*\" >&2; exit 1; }",
        menu_bar,
        edit_menu,
        EDIT_MENU_CHECK.search(source).group(0),
        "check_edit_menu",
        "echo 'the launch check went on'",
    ])
    return subprocess.run([BASH, "-c", program], capture_output=True, check=False)


@unittest.skipUnless(BASH, "the macOS launch check is a bash script")
class EditMenuCheckTests(unittest.TestCase):
    def test_the_edit_menu_check_passes_when_the_menu_holds_every_edit_action(self):
        result = run_edit_menu_check(LISTED_MENU_BAR, FULL_EDIT_MENU)

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(b"The Edit menu holds Undo, Redo, Cut, Copy, Paste and Select All.", result.stdout)

    def test_the_edit_menu_check_fails_whenever_it_cannot_check(self):
        cases = {
            "System Events refused": (
                "menu_bar_titles() { echo 'osascript is not allowed assistive access (-1719)'; return 1; }",
                FULL_EDIT_MENU),
            "no Edit menu": ("menu_bar_titles() { printf 'Apple\\nCode Goblins\\n'; }", FULL_EDIT_MENU),
            "items unreadable": (LISTED_MENU_BAR, "menu_item_titles() { echo 'error -1728'; return 1; }"),
            "no Paste": (LISTED_MENU_BAR, "menu_item_titles() { printf 'Undo\\nRedo\\nCut\\nCopy\\nSelect All\\n'; }"),
        }
        for case, (menu_bar, edit_menu) in cases.items():
            with self.subTest(case=case):
                result = run_edit_menu_check(menu_bar, edit_menu)

                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertIn(b"FAILED:", result.stderr)
                self.assertNotIn(b"the launch check went on", result.stdout)


if __name__ == "__main__":
    unittest.main()
