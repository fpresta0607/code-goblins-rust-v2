import importlib.util
import unittest
from pathlib import Path

SPEC = importlib.util.spec_from_file_location(
    "production_preflight", Path(__file__).with_name("production-preflight.py")
)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class ProductionPreflightTests(unittest.TestCase):
    evidence = (
        "PASS | 0123456789abcdef0123456789abcdef01234567 | Ubuntu 24.04 x86_64 | "
        "Rust 1.95.0 | Run the gate qualification | Loopback only | "
        "<https://github.com/example/project/actions/runs/123>"
    )

    def plan(self, state="x"):
        return "\n".join(f"- [{state}] {item} Requirement."
                         for item in sorted(MODULE.EXPECTED))

    def evidence_for(self, gates):
        return "\n".join(f"- Evidence {gate} | {self.evidence}" for gate in sorted(gates))

    def test_open_contract_cannot_pass(self):
        report = MODULE.inspect(self.plan(" "))
        self.assertEqual(len(report["open"]), 53)
        self.assertFalse(report["checklist_complete"])

    def test_gate_deferred_past_the_release_is_not_a_release_requirement(self):
        self.assertNotIn("F03", MODULE.EXPECTED)
        report = MODULE.inspect(self.plan() + "\n- [ ] F03 Deferred.")
        self.assertEqual(report["unexpected"], ["F03"])

    def test_all_checked_is_not_authorization(self):
        report = MODULE.inspect(self.plan() + "\n" + self.evidence_for(MODULE.EXPECTED))
        self.assertTrue(report["checklist_complete"])
        self.assertFalse(report["signing_or_publication_authorized"])

    def test_checked_gate_without_a_passing_receipt_blocks_completion(self):
        plan = self.plan() + "\n" + self.evidence_for(MODULE.EXPECTED - {"A01"})
        for receipt in (
            "",
            self.evidence.replace("PASS", "FAIL"),
            self.evidence.replace("0123456789abcdef0123456789abcdef01234567", "0123456"),
            self.evidence.replace("Ubuntu 24.04 x86_64", ""),
            self.evidence.replace("Rust 1.95.0", ""),
            self.evidence.replace("Run the gate qualification", ""),
            self.evidence.replace("Loopback only", ""),
            self.evidence.replace("https://", "file:///"),
        ):
            with self.subTest(receipt=receipt):
                report = MODULE.inspect(plan + f"\n- Evidence A01 | {receipt}")
                self.assertFalse(report["checklist_complete"])
                self.assertEqual(report["missing_evidence"], ["A01"])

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
