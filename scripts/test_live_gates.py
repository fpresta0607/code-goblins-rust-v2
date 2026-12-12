import contextlib
import copy
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import tomllib
import unittest
from unittest.mock import patch

from gate_obligations import OBLIGATIONS


SCRIPT = Path(__file__).with_name("live-gates.py")
SPEC = importlib.util.spec_from_file_location("live_gates", SCRIPT)
LIVE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(LIVE)


class LiveGateTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name)
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        self.enterContext(patch.object(LIVE, "fixture_turn", return_value=[
            {"sessionUpdate": "agent_message_chunk"}, {"sessionUpdate": "tool_call_update"},
            {"sessionUpdate": "compaction_update", "status": "completed"},
        ]))

    def test_rehearsal_drives_the_real_peer_without_collecting_messages(self):
        result = subprocess.run([sys.executable, str(SCRIPT), "--directory", str(self.folder), "--rehearse"],
                                text=True, capture_output=True, timeout=60, check=True)
        self.assertIn("No live evidence", result.stdout)
        report = LIVE.read(self.folder / "final-complete.json")
        self.assertEqual(report["label"], "fixture")
        qualifications = [row for row in report["observations"] if row["binding"]["scenario"] == "qualify"]
        self.assertEqual(len(qualifications), 10)
        for row in qualifications:
            self.assertEqual(row["binding"]["label"], "fixture")
            self.assertEqual(row["checks"], dict.fromkeys(LIVE.QUALIFICATION.split(), True))
            self.assertEqual(set(row["measurements"]), {"cost_microusd", "billing", "qualified_until"})
        for text in ("private prompt", "old history", "foreign output", "final answer", "raw-input-marker"):
            self.assertNotIn(text, json.dumps(report) + result.stdout + result.stderr)
        with self.assertRaises(ValueError):
            LIVE.run(self.folder, "final", "live")

    def test_help_lists_the_owner_actions_in_run_order(self):
        result = subprocess.run([sys.executable, str(SCRIPT), "--help"], text=True, capture_output=True, check=True)
        remaining = result.stdout
        for phase in LIVE.PHASES:
            for number, (install, account, scenario, action, _) in enumerate(LIVE.sequence(phase), 1):
                expected = f"{phase}-{number:02d}  {install} / {account} / {scenario}"
                self.assertIn(expected, remaining)
                remaining = remaining.split(expected, 1)[1]
                self.assertIn(action, remaining)

    def test_an_expired_qualification_blocks_the_next_owner_action(self):
        now = int(time.time())
        plan = LIVE.fixture_plan("pre-removal")
        plan["expires"] = now + 7200
        LIVE.write(self.folder / "pre-removal.json", plan)
        LIVE.run(self.folder, "pre-removal", "fixture")
        with patch.object(LIVE.time, "time", return_value=now + 3700), self.assertRaisesRegex(ValueError, "qualification expired"):
            LIVE.run(self.folder, "pre-removal", "fixture")

    def test_live_matrix_matches_gate_obligations_for_each_platform(self):
        LIVE.rehearse(self.folder)
        report = LIVE.read(self.folder / "final-complete.json")
        observed = set()
        for row in report["observations"]:
            binding = row["binding"]
            platform = binding["platform"]
            observed.add(f"{platform}:{binding['scenario']}")
            observed.add(f"{platform}:{binding['phase']}")
            observed.add(f"{platform}:live-gates-final")
            if binding["scenario"] == "qualify":
                observed.add(f"{platform}:{binding['account_alias']}")
        required = {test for tests in OBLIGATIONS.values() for test in tests
                    if test.startswith(("live-linux:", "live-wsl:"))}
        self.assertFalse(required - observed)
        for account in LIVE.PRIMARY:
            cases = [row["binding"]["scenario"] for row in report["observations"]
                     if row["binding"]["account_alias"] == account]
            self.assertEqual(cases.count("discovery"), 4 if account == "claude-code" else 2)
            self.assertEqual(cases.count("session-continuity"), 2)
            for case in ("permissions", "steer", "reconcile", "tool-activity"):
                self.assertEqual(cases.count(case), 1)

    def test_final_requires_an_intact_pre_removal_checkpoint(self):
        LIVE.write(self.folder / "pre-removal.json", LIVE.fixture_plan("pre-removal"))
        LIVE.write(self.folder / "final.json", LIVE.fixture_plan("final"))
        with self.assertRaisesRegex(ValueError, "pre-removal"):
            LIVE.run(self.folder, "final", "fixture")
        self.assertFalse((self.folder / "final-01-request.json").exists())
        LIVE.run(self.folder, "pre-removal", "fixture")
        (self.folder / "pre-removal-02-result.json").unlink()
        with self.assertRaisesRegex(ValueError, "missing completed"):
            LIVE.run(self.folder, "final", "fixture")

    def prepare_sign_in(self):
        plan = LIVE.fixture_plan("pre-removal")
        plan["label"] = "live"
        for agent in plan["installations"]["original"]["agents"].values():
            agent["model"] = "test-model"
        LIVE.write(self.folder / "pre-removal.json", plan)
        with patch("builtins.input", side_effect=KeyboardInterrupt), patch.object(LIVE, "fixture_result") as fake:
            with self.assertRaises(KeyboardInterrupt):
                LIVE.run(self.folder, "pre-removal", "live")
            fake.assert_not_called()
        first = LIVE.read(self.folder / "pre-removal-01-request.json")
        self.assertEqual(first["binding"]["scenario"], "sign-in")
        with self.assertRaisesRegex(ValueError, "fixture cannot"):
            LIVE.fixture_result(first)
        LIVE.write(self.folder / "pre-removal-01-result.json", {
            "binding": first["binding"], "request_id": first["request_id"], "observed": first["issued"],
            "checks": {"signed_in": True, "probed": True}, "measurements": {}, "receipt_sha256": LIVE.digest("sign-in"),
        })
        return first

    def test_interrupted_sign_in_waits_and_resumes_without_repeating_completed_actions(self):
        first = self.prepare_sign_in()
        with patch("builtins.input", side_effect=EOFError) as pause, self.assertRaisesRegex(ValueError, "harness item 9"):
            LIVE.run(self.folder, "pre-removal", "live")
        pause.assert_called_once()
        self.assertEqual(first, LIVE.read(self.folder / "pre-removal-01-request.json"))
        second = LIVE.read(self.folder / "pre-removal-02-request.json")
        self.assertEqual(second["binding"]["scenario"], "qualify")
        self.assertFalse((self.folder / "pre-removal-complete.json").exists())

    def test_owner_cli_identifies_the_missing_harness_item_without_echoing_input(self):
        self.prepare_sign_in()
        command = [sys.executable, str(SCRIPT), "--phase", "pre-removal", "--directory", str(self.folder)]
        result_path = self.folder / "pre-removal-02-result.json"
        for payload, item in (
            (None, 9),
            ({"outcome": "challenge_passed", "scope": "private detail"}, 8),
            ({"checks": {"stream": True}}, 8),
            ({"checks": dict.fromkeys(LIVE.QUALIFICATION.split(), True)}, 9),
        ):
            if payload is not None:
                result_path.write_text(json.dumps(payload))
            with self.subTest(item=item, payload=payload):
                result = subprocess.run(command, input="\n", text=True, capture_output=True,
                                        env={}, timeout=10)
                self.assertEqual(result.returncode, 1)
                self.assertIn(f"harness item {item}", result.stderr)
                self.assertIn("pre-removal-02-result.json", result.stderr)
                self.assertNotIn("private detail", result.stdout + result.stderr)
                self.assertFalse((self.folder / "pre-removal-03-request.json").exists())
                self.assertFalse((self.folder / "pre-removal-complete.json").exists())

    def test_each_qualification_step_is_required_even_if_the_request_is_altered(self):
        LIVE.rehearse(self.folder)
        request = LIVE.read(self.folder / "pre-removal-02-request.json")
        receipt = LIVE.read(self.folder / "pre-removal-02-result.json")
        steps = {"start", "stream", "tool_once", "cancel", "loaded_turn", "connector"}
        self.assertEqual(receipt["checks"], dict.fromkeys(steps, True))
        self.assertEqual(receipt["binding"]["qualification_revision"], "acp-six-step-v1")
        for step in steps:
            remaining = {key: True for key in steps - {step}}
            with self.subTest(step=step), self.assertRaisesRegex(ValueError, "harness item 8"):
                LIVE.validate_result(dict(receipt, checks=remaining), dict(request, checks=" ".join(remaining)),
                                     set(), {}, time.time())

    def test_wrong_build_agent_or_session_never_qualifies(self):
        LIVE.rehearse(self.folder)
        request = LIVE.read(self.folder / "pre-removal-02-request.json")
        result = LIVE.read(self.folder / "pre-removal-02-result.json")
        for key in request["binding"]:
            wrong = copy.deepcopy(result)
            wrong["binding"][key] = "different"
            with self.subTest(field=key), self.assertRaises(ValueError):
                LIVE.validate_result(wrong, request, set(), {}, time.time())

    def test_partial_duplicate_stale_or_unsanitized_qualification_is_refused(self):
        LIVE.rehearse(self.folder)
        request = LIVE.read(self.folder / "pre-removal-02-request.json")
        result = LIVE.read(self.folder / "pre-removal-02-result.json")
        checks = result["checks"]
        now = int(time.time())
        for change in ({"checks": {}}, {"checks": dict(checks, stream=False)},
                       {"checks": dict(checks, connector=1)}, {"observed": request["issued"] - 1},
                       {"observed": now + 10}, {"request_id": "old"}, {"prompt": "private"},
                       {"measurements": dict(result["measurements"], qualified_until=now)},
                       {"measurements": dict(result["measurements"], cost_microusd=True)},
                       {"measurements": dict(result["measurements"], account="private")}):
            with self.subTest(field=next(iter(change))), self.assertRaises(ValueError):
                LIVE.validate_result({**result, **change}, request, set(), {}, now)
        seen = set()
        LIVE.validate_result(result, request, seen, {}, now)
        with self.assertRaisesRegex(ValueError, "duplicate"):
            LIVE.validate_result(result, request, seen, {}, now)
        with self.assertRaises(ValueError):
            LIVE.validate_result({"outcome": "challenge_passed"}, request, set(), {}, now)

    def test_continuity_checks_compare_original_values_across_restarts_and_upgrade(self):
        LIVE.rehearse(self.folder)
        rows = LIVE.read(self.folder / "final-complete.json")["observations"]
        history = {}
        for row in rows:
            scenario = row["binding"]["scenario"]
            if scenario not in ("discovery", "ceo-upgrade", "session-continuity", "transfer"):
                continue
            for key in row["measurements"]:
                history[scenario, key] = True
                altered = copy.deepcopy(row)
                altered["measurements"][key] = LIVE.digest("other") if key != "notes_bytes" else 5000
                with self.subTest(scenario=scenario, field=key), self.assertRaises(ValueError):
                    self.replay_with_change(rows, row, altered)
        self.assertIn(("discovery", "skills"), history)

    def replay_with_change(self, rows, original, replacement):
        continuity = {}
        seen = set()
        for row in rows:
            if row is original:
                row = replacement
            request = {"binding": row["binding"], "request_id": row["request_id"],
                       "issued": row["observed"], "checks": " ".join(row["checks"])}
            LIVE.validate_result(row, request, seen, continuity, time.time())

    def test_relabeling_fixture_plans_cannot_produce_live_evidence(self):
        for phase in LIVE.PHASES:
            plan = LIVE.fixture_plan(phase)
            plan["label"] = "live"
            with self.subTest(phase=phase), self.assertRaises(ValueError):
                LIVE.validate_plan(plan, phase, "live")

    def test_live_rejects_false_permission_duration_or_unsolicited_steer(self):
        LIVE.rehearse(self.folder)
        for path in self.folder.glob("final-*-request.json"):
            request = LIVE.read(path)
            scenario = request["binding"]["scenario"]
            if scenario in ("permissions", "steer"):
                result = LIVE.read(path.with_name(path.name.replace("request", "result")))
                result["measurements"] = ({"pending_seconds": 300} if scenario == "permissions" else
                                          {"advertised": False, "delivered": "steered"})
                with self.subTest(scenario=scenario), self.assertRaises(ValueError):
                    LIVE.validate_result(result, request, set(), {}, time.time())

    def test_duplicate_json_field_and_extra_receipt_are_rejected(self):
        path = self.folder / "duplicate.json"
        path.write_text('{"id":1,"id":2}')
        with self.assertRaisesRegex(ValueError, "duplicate"):
            LIVE.read(path)
        path.unlink()
        LIVE.rehearse(self.folder)
        (self.folder / "final-99-result.json").write_bytes((self.folder / "final-01-result.json").read_bytes())
        with self.assertRaises(ValueError):
            LIVE.run(self.folder, "final", "fixture")

    def test_receipt_mutation_or_plan_replacement_invalidates_the_session(self):
        LIVE.rehearse(self.folder)
        file = self.folder / "final-02-result.json"
        result = LIVE.read(file)
        result["measurements"]["cost_microusd"] += 1
        file.write_text(json.dumps(result))
        with self.assertRaises(ValueError):
            LIVE.run(self.folder, "final", "fixture")
        plan = LIVE.read(self.folder / "pre-removal.json")
        plan["version"] = "1.2"
        (self.folder / "pre-removal.json").write_text(json.dumps(plan))
        with self.assertRaises(ValueError):
            LIVE.run(self.folder, "pre-removal", "fixture")

    def test_current_release_version_and_prerelease_pins_are_valid(self):
        release = tomllib.loads((LIVE.ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
        for value in (release, "2.0.0-3", "2.0.0-rc.1", "0.91.0+linux"):
            with self.subTest(value=value):
                LIVE.version(value)
        for value in ("latest", None, "1.", "1.0\n", "2.0+?", "2.0+"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                LIVE.version(value)

    def test_clean_installs_must_be_distinct_and_match_the_frozen_package(self):
        for field in ("package_sha256", "binary_sha256", "installation"):
            plan = LIVE.fixture_plan("final")
            hosts = plan["installations"]
            hosts["ubuntu"][field] = hosts["windows"][field]
            with self.subTest(field=field), self.assertRaises(ValueError):
                LIVE.validate_plan(plan, "final", "fixture")
        plan["expires"] = 0
        with self.assertRaisesRegex(ValueError, "expired"):
            LIVE.validate_plan(plan, "final", "fixture")
