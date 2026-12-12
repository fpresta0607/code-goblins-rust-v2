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
import uuid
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
            receipt = LIVE.read(self.folder / "qualifications" / f"{row['run_id']}.json")
            self.assertEqual(receipt["source"], "ad_hoc")
            self.assertIsNone(receipt["binding"]["machine_id"])
            self.assertEqual(receipt["steps"], dict.fromkeys(LIVE.QUALIFICATION.split(), "passed"))
            self.assertEqual(receipt["outcome"], "passed")
            self.assertEqual(receipt["schema_version"], 1)
        self.assertFalse((self.folder / "pre-removal-02-result.json").exists())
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
                observed.add(f"{platform}:{binding['account_slot']}")
        required = {test for tests in OBLIGATIONS.values() for test in tests
                    if test.startswith(("live-linux:", "live-wsl:"))}
        self.assertFalse(required - observed)
        for account in LIVE.PRIMARY:
            cases = [row["binding"]["scenario"] for row in report["observations"]
                     if row["binding"]["account_slot"] == account]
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
        run_id = LIVE.read(self.folder / "pre-removal-02-run.json")
        (self.folder / "qualifications" / f"{run_id}.json").unlink()
        with self.assertRaisesRegex(ValueError, "harness item 9"):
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

    def installed_receipt(self):
        self.prepare_sign_in()
        run_id = str(uuid.uuid4())
        self.state = self.folder / "state"
        directory = self.state / "qualifications"
        directory.mkdir(parents=True)
        with patch("builtins.input", return_value=run_id), self.assertRaisesRegex(ValueError, "harness item 9"):
            LIVE.run(self.folder, "pre-removal", "live", self.state)
        self.request = LIVE.read(self.folder / "pre-removal-02-request.json")
        self.path = directory / f"{run_id}.json"
        self.machine = str(uuid.UUID(int=1))
        self.receipt = {
            "schema_version": 1, "run_id": run_id, "source": "installed",
            "binding": {
                "machine_id": self.machine, "build_sha256": LIVE.digest("pre-removallive-linuxengine"),
                "platform": "linux-x86_64", "registry_id": "claude-acp", "adapter_version": "1.0.0",
                "adapter_sha256": LIVE.digest("claude-acp"), "program_sha256": LIVE.digest("programclaude-acp"),
                "launch_sha256": LIVE.digest("claude-code"), "account_alias": "default",
                "sdk_version": "5.6.1", "scenario": "acp-six-step-v1",
            },
            "started_at_ms": self.request["issued_ms"], "finished_at_ms": self.request["issued_ms"],
            "continuation": "load", "outcome": "passed",
            "steps": {"negotiate": "passed", "stream": "passed", "permission_tool": "passed",
                      "cancel": "passed", "continue_session": "passed", "connector": "passed"},
        }
        return run_id

    def test_owner_command_and_export_path_use_the_pending_operation(self):
        with contextlib.redirect_stdout(io.StringIO()) as first:
            run_id = self.installed_receipt()
        command = ('python3 scripts/qualify-acp-local.py --binary "$BINARY" --state-dir "$STATE" '
                   '--agent claude-acp --agent-version 1.0.0 --account default '
                   f'--operation-id {self.request["request_id"]} --allow-provider-call')
        self.assertIn(command, first.getvalue().splitlines())
        LIVE.write(self.path, self.receipt)
        with contextlib.redirect_stdout(io.StringIO()) as resumed, \
                patch("builtins.input", side_effect=[str(self.path), EOFError]), self.assertRaises(EOFError):
            LIVE.run(self.folder, "pre-removal", "live", self.state)
        self.assertIn(command, resumed.getvalue().splitlines())
        self.assertEqual(LIVE.read(self.folder / "pre-removal-02-run.json"), run_id)
        self.assertTrue((self.folder / "pre-removal-03-request.json").exists())

    def test_owner_path_must_match_the_exact_local_export(self):
        self.installed_receipt()
        LIVE.write(self.path, self.receipt)
        for path in (self.folder / self.path.name, self.path.with_suffix(".txt"),
                     self.state / "other" / ".." / "qualifications" / self.path.name):
            with self.subTest(path=path), patch("builtins.input", return_value=str(path)), self.assertRaisesRegex(
                    ValueError, "export path"):
                LIVE.run(self.folder, "pre-removal", "live", self.state)
        self.assertFalse((self.folder / "pre-removal-02-run.json").exists())

    def test_installed_export_size_matches_the_qualifier_limit(self):
        run_id = self.installed_receipt()
        payload = json.dumps(self.receipt).encode().ljust(16384)
        self.path.write_bytes(payload)
        LIVE.read_qualification(self.state, run_id, self.request, set())
        self.path.write_bytes(payload + b" ")
        with self.assertRaisesRegex(ValueError, "oversized"):
            LIVE.read_qualification(self.state, run_id, self.request, set())

    def test_cli_reads_only_the_requested_installed_file_and_rechecks_on_resume(self):
        run_id = self.installed_receipt()
        command = [sys.executable, str(SCRIPT), "--phase", "pre-removal", "--directory", str(self.folder),
                   "--state-dir", str(self.state)]
        for payload, reason in (
            (None, "harness item 9"),
            ({"outcome": "challenge_passed", "scope": "private detail"}, "harness item 8"),
            (dict(self.receipt, steps={"stream": "passed"}), "harness item 8"),
            (dict(self.receipt, source="ad_hoc"), "installed"),
            (dict(self.receipt, run_id=str(uuid.uuid4())), "run_id"),
            (dict(self.receipt, prompt="private detail"), "fields"),
        ):
            if payload is not None:
                self.path.write_text(json.dumps(payload))
            with self.subTest(reason=reason):
                result = subprocess.run(command, input=run_id + "\n", text=True, capture_output=True,
                                        env={}, timeout=10)
                self.assertEqual(result.returncode, 1)
                self.assertIn(reason, result.stderr)
                self.assertNotIn("private detail", result.stdout + result.stderr)
                self.assertFalse((self.folder / "pre-removal-03-request.json").exists())
        self.path.write_text(json.dumps(self.receipt))
        with patch("builtins.input", side_effect=[run_id, EOFError]), self.assertRaises(EOFError):
            LIVE.run(self.folder, "pre-removal", "live", self.state)
        self.assertEqual(LIVE.read(self.folder / "pre-removal-02-run.json"), run_id)
        self.assertTrue((self.folder / "pre-removal-03-request.json").exists())
        self.path.write_text(json.dumps(dict(self.receipt, outcome="failed")))
        with patch("builtins.input") as pause, self.assertRaisesRegex(ValueError, "outcome"):
            LIVE.run(self.folder, "pre-removal", "live", self.state)
        pause.assert_not_called()

    def test_qualification_rejects_unsafe_paths_wrong_source_or_stale_run(self):
        run_id = self.installed_receipt()
        for value in ("../other", None, 1, "123", run_id.upper(), run_id.replace("-", "")):
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "UUID"):
                LIVE.read_qualification(self.state, value, self.request, set())
        for change in ({"schema_version": True}, {"schema_version": 2}, {"source": "fixture"},
                       {"continuation": None}, {"continuation": "unknown"}, {"outcome": "not_run"},
                       {"started_at_ms": self.request["issued_ms"] - 1}, {"started_at_ms": False},
                       {"finished_at_ms": self.request["issued_ms"] - 1},
                       {"finished_at_ms": int(time.time() * 1000) + 60000}):
            self.path.write_text(json.dumps({**self.receipt, **change}))
            with self.subTest(change=change), self.assertRaises(ValueError):
                LIVE.read_qualification(self.state, run_id, self.request, set())
        self.path.write_bytes(json.dumps(self.receipt).encode("utf-16"))
        with self.assertRaisesRegex(ValueError, "UTF-8"):
            LIVE.read_qualification(self.state, run_id, self.request, set())
        self.path.write_text(json.dumps(self.receipt))
        seen = set()
        row = LIVE.read_qualification(self.state, run_id, self.request, seen)
        self.assertNotIn(self.machine, json.dumps(row))
        with self.assertRaisesRegex(ValueError, "duplicate"):
            LIVE.read_qualification(self.state, run_id, self.request, seen)

    def test_every_binding_value_and_step_must_match_in_the_same_file(self):
        run_id = self.installed_receipt()
        for key in self.receipt["binding"]:
            wrong = copy.deepcopy(self.receipt)
            wrong["binding"][key] = str(uuid.uuid4()) if key == "machine_id" else "different"
            self.path.write_text(json.dumps(wrong))
            with self.subTest(field=key), self.assertRaisesRegex(ValueError, key):
                LIVE.read_qualification(self.state, run_id, self.request, set())
        for step in self.receipt["steps"]:
            for status in ("failed", "not_run", True, None):
                wrong = copy.deepcopy(self.receipt)
                wrong["steps"][step] = status
                self.path.write_text(json.dumps(wrong))
                with self.subTest(step=step, status=status), self.assertRaisesRegex(ValueError, step):
                    LIVE.read_qualification(self.state, run_id, self.request, set())

    def test_same_connection_cannot_prove_a_legacy_session_load(self):
        run_id = self.installed_receipt()
        self.path.write_text(json.dumps(dict(self.receipt, continuation="same_connection")))
        with self.assertRaisesRegex(ValueError, "continuity"):
            LIVE.read_qualification(self.state, run_id, self.request, set())
        self.request["binding"]["phase"] = "final"
        self.request["binding"]["install"] = "ubuntu"
        row = LIVE.read_qualification(self.state, run_id, self.request, set())
        self.assertEqual(row["continuation"], "same_connection")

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
            if row["binding"]["scenario"] == "qualify":
                continue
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
        run_id = LIVE.read(self.folder / "final-02-run.json")
        file = self.folder / "qualifications" / f"{run_id}.json"
        result = LIVE.read(file)
        result["binding"]["adapter_sha256"] = LIVE.digest("replaced")
        file.write_text(json.dumps(result))
        with self.assertRaises(ValueError):
            LIVE.run(self.folder, "final", "fixture")
        plan = LIVE.read(self.folder / "pre-removal.json")
        plan["version"] = "1.2"
        (self.folder / "pre-removal.json").write_text(json.dumps(plan))
        with self.assertRaises(ValueError):
            LIVE.run(self.folder, "pre-removal", "fixture")

    def test_plan_requires_an_installable_adapter_version_and_local_alias(self):
        plan = LIVE.fixture_plan("pre-removal")
        agent = plan["installations"]["original"]["agents"]["claude-code"]
        agent["adapter_version"] = "2.0.0-rc.1+linux"
        LIVE.validate_plan(plan, "pre-removal", "fixture")
        for key, value in (("adapter_version", "1.0"), ("adapter_version", "1.2.3.4"),
                           ("account_alias", "con"), ("account_alias", "com1"), ("account_alias", "lpt9")):
            with self.subTest(value=value), patch.dict(agent, {key: value}), self.assertRaises(ValueError):
                LIVE.validate_plan(plan, "pre-removal", "fixture")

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
