import importlib.util
from pathlib import Path
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("mark_msi_program", Path(__file__).with_name("mark-msi-program.py"))
MARK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MARK)


class MarkMsiProgramTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.program = Path(self.temp.name) / "goblins-desktop.exe"

    def test_marks_the_one_bundle_type_marker_as_msi(self):
        self.program.write_bytes(b"MZ head " + MARK.UNKNOWN + b" tail")

        MARK.mark(self.program)

        self.assertEqual(self.program.read_bytes(), b"MZ head " + MARK.MSI + b" tail")

    def test_refuses_a_program_without_exactly_one_marker(self):
        for count in (0, 2):
            with self.subTest(count=count):
                original = b"MZ" + MARK.UNKNOWN * count
                self.program.write_bytes(original)

                with self.assertRaisesRegex(ValueError, f"found {count}"):
                    MARK.mark(self.program)
                self.assertEqual(self.program.read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
