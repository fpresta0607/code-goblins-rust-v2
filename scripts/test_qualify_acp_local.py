import importlib.util
from pathlib import Path
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("qualify_acp", Path(__file__).with_name("qualify-acp-local.py"))
QUALIFY = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(QUALIFY)


class QualificationTests(unittest.TestCase):
    def test_challenge_requires_clean_session_end(self):
        report = {"protocol":"acp-v1", "stop_reason":"end_turn",
                  "events":{"assistant_text":"GOBLINS-fixture", "message_chunks":1,
                            "truncated":False,"denied_permissions":0,"tool_calls":0,"tool_updates":0}}
        self.assertTrue(QUALIFY.evaluate(report,"GOBLINS-fixture"))
        self.assertFalse(QUALIFY.evaluate(report,"different"))
        for field, value in [("truncated",True),("tool_calls",1),("denied_permissions",1),("message_chunks",0)]:
            self.assertFalse(QUALIFY.evaluate({**report,"events":{**report["events"],field:value}},"GOBLINS-fixture"))
        self.assertFalse(QUALIFY.evaluate({**report,"stop_reason":"cancelled"},"GOBLINS-fixture"))

    def test_private_receipt_is_not_overwritten(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root).resolve() / "report.json"
            QUALIFY.private_receipt(path,{"outcome":"started_uncertain"})
            self.assertEqual(path.stat().st_mode & 0o777,0o600)
            with self.assertRaises(FileExistsError):
                QUALIFY.private_receipt(path,{"outcome":"passed"})
            self.assertIn("started_uncertain",path.read_text())
