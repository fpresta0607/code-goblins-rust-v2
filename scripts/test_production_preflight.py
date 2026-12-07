import importlib.util
import unittest
from pathlib import Path

SPEC = importlib.util.spec_from_file_location(
    "production_preflight", Path(__file__).with_name("production-preflight.py")
)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class ProductionPreflightTests(unittest.TestCase):
    def plan(self, state="x"):
        return "\n".join(f"- [{state}] {item} Requirement."
                         for item in sorted(MODULE.EXPECTED))

    def test_open_contract_cannot_pass(self):
        report = MODULE.inspect(self.plan(" "))
        self.assertEqual(len(report["open"]), 79)
        self.assertFalse(report["checklist_complete"])

    def test_all_checked_is_not_authorization(self):
        report = MODULE.inspect(self.plan())
        self.assertTrue(report["checklist_complete"])
        self.assertFalse(report["signing_or_publication_authorized"])

    def test_deleted_or_duplicate_requirement_fails_closed(self):
        rows = self.plan().splitlines()
        report = MODULE.inspect("\n".join(rows[1:]))
        self.assertFalse(report["checklist_complete"])
        self.assertEqual(len(report["missing"]), 1)
        report = MODULE.inspect("\n".join(rows + [rows[0]]))
        self.assertFalse(report["checklist_complete"])
        self.assertEqual(len(report["duplicates"]), 1)

    def test_unknown_requirement_requires_contract_update(self):
        report = MODULE.inspect(self.plan() + "\n- [x] A99 Extra.")
        self.assertFalse(report["checklist_complete"])
        self.assertEqual(report["unexpected"], ["A99"])
