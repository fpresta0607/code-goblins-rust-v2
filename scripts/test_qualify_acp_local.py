import importlib.util
from pathlib import Path
import platform
import unittest
from uuid import uuid4


SPEC = importlib.util.spec_from_file_location("qualify_acp", Path(__file__).with_name("qualify-acp-local.py"))
QUALIFY = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(QUALIFY)


class QualificationTests(unittest.TestCase):
    def setUp(self):
        self.binding = dict.fromkeys(QUALIFY.DIGESTS, "a" * 64)
        self.binding.update(registry_id="fixture", adapter_version="1.0.0", account_alias="work",
                            machine_id=str(uuid4()), sdk_version="5.6.1", scenario="acp-six-step-v1",
                            platform=f"{platform.system().lower()}-{platform.machine()}")
        self.report = dict(schema_version=1, source="installed", run_id=str(uuid4()), binding=self.binding,
                           started_at_ms=1, finished_at_ms=2, continuation="load", outcome="passed",
                           steps=dict.fromkeys(QUALIFY.STEPS, "passed"))

    def passes(self, **changes):
        return QUALIFY.evaluate({**self.report, **changes}, "fixture", "1.0.0", "work", "a" * 64)

    def test_only_a_complete_installed_run_can_pass(self):
        self.assertTrue(self.passes())
        self.assertTrue(self.passes(continuation="same_connection"))
        for field, value in [("source", "ad_hoc"), ("outcome", "failed"), ("run_id", "../other"),
                             ("finished_at_ms", 0), ("raw_prompt", "private"), ("schema_version", True)]:
            with self.subTest(field=field):
                self.assertFalse(self.passes(**{field: value}))
        for name in QUALIFY.STEPS:
            with self.subTest(step=name):
                self.assertFalse(self.passes(steps={**self.report["steps"], name: "not_run"}))

    def test_binding_must_match_the_owner_request(self):
        for name in self.binding:
            with self.subTest(field=name):
                self.assertFalse(self.passes(binding={**self.binding, name: "wrong"}))
        self.assertFalse(self.passes(binding={**self.binding, "build_sha256": "b" * 64}))
