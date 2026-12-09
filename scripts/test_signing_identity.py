import contextlib
import importlib.util
import io
from pathlib import Path
import unittest

SPEC = importlib.util.spec_from_file_location("signing_identity", Path(__file__).with_name("signing-identity.py"))
IDENTITY = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(IDENTITY)

COMPANY = "Example Goblin Works Ltd"
TEAM = "ABCDE12345"


def identity(name, team=TEAM):
    return f"Developer ID Application: {name} ({team})"


class SigningIdentityTests(unittest.TestCase):
    def test_signer_names_the_company_only_when_the_name_is_exactly_the_publisher(self):
        cases = {
            "exact form": (identity(COMPANY), COMPANY, IDENTITY.COMPANY),
            "a person": (identity("Avery Placeholder"), COMPANY, IDENTITY.INDIVIDUAL),
            "comma in the name": (identity("Example Goblins, Inc."), "Example Goblins, Inc.", IDENTITY.COMPANY),
            "parentheses in the name": (identity("Example Goblins (Europe) Ltd"), "Example Goblins (Europe) Ltd", IDENTITY.COMPANY),
            "different case": (identity(COMPANY.lower()), COMPANY, IDENTITY.INDIVIDUAL),
            "the publisher only as a prefix": (identity(f"{COMPANY} Holdings"), COMPANY, IDENTITY.INDIVIDUAL),
        }
        for label, (value, publisher, expected) in cases.items():
            with self.subTest(label):
                self.assertEqual(IDENTITY.signer(value, publisher), expected)

    def test_signer_refuses_anything_but_the_exact_identity_form(self):
        cases = {
            "trailing space after the identity": (identity(COMPANY) + " ", COMPANY),
            "space before the team ID": (identity(COMPANY + " "), COMPANY),
            "space after the colon": ("Developer ID Application:  " + COMPANY + f" ({TEAM})", COMPANY),
            "missing team ID": (f"Developer ID Application: {COMPANY}", COMPANY),
            "empty team ID": (identity(COMPANY, ""), COMPANY),
            "short team ID": (identity(COMPANY, "ABC123"), COMPANY),
            "lowercase team ID": (identity(COMPANY, TEAM.lower()), COMPANY),
            "another certificate type": (f"Apple Development: {COMPANY} ({TEAM})", COMPANY),
            "empty identity": ("", COMPANY),
            "empty publisher": (identity(COMPANY), ""),
            "publisher with a trailing space": (identity(COMPANY), COMPANY + " "),
        }
        for label, (value, publisher) in cases.items():
            with self.subTest(label), self.assertRaises(ValueError):
                IDENTITY.signer(value, publisher)

    def test_command_prints_the_verdict_and_refuses_with_exit_status_two(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            IDENTITY.main(["--identity", identity(COMPANY), "--publisher", COMPANY])
        self.assertEqual(output.getvalue(), "company\n")
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors), self.assertRaises(SystemExit) as raised:
            IDENTITY.main(["--identity", f"Developer ID Application: {COMPANY}", "--publisher", COMPANY])
        self.assertEqual(raised.exception.code, 2)
        self.assertIn("Signing identity refused", errors.getvalue())

    def test_command_never_repeats_the_identity_or_the_name(self):
        person = "Avery Placeholder"
        for value in (identity(person), f"Developer ID Application: {person}", identity(person) + " "):
            with self.subTest(value):
                output, errors = io.StringIO(), io.StringIO()
                with contextlib.redirect_stdout(output), contextlib.redirect_stderr(errors), contextlib.suppress(SystemExit):
                    IDENTITY.main(["--identity", value, "--publisher", COMPANY])
                self.assertNotIn(person, output.getvalue() + errors.getvalue())


if __name__ == "__main__":
    unittest.main()
