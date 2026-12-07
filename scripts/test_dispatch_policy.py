import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("dispatch_policy", Path(__file__).with_name("dispatch-policy.py"))
POLICY = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(POLICY)


def source():
    return {"default_lane":"build", "escalate_to":"deep", "lanes":{
        "build":{"harness":"codex", "model":"writer", "effort":"high"},
        "deep":{"harness":"claude", "model":"lead"},
        "verification":{"harness":"codex", "model":"review"}},
        "fallbacks":{"build":["deep"]}, "roles":{"build":{"verify":["verification"],"fix":["deep"]}}}


class ImportTests(unittest.TestCase):
    def test_v1_roles_and_explicit_account_mapping(self):
        result = POLICY.convert_v1(source(), {"codex":"codex-personal", "claude":"claude-work"})
        self.assertEqual(result["lanes"]["build"]["profile_id"], "codex-personal")
        self.assertEqual(result["roles"]["build"]["repair"], ["deep"])
        self.assertEqual(result["roles"]["build"]["review"], ["verification"])
        self.assertEqual(result["quota"], [])
        with self.assertRaises(ValueError):
            POLICY.convert_v1(source(), {"codex":"codex-personal"})

    def test_refuses_unknown_lane_or_unsupported_effort(self):
        invalid = source()
        invalid["fallbacks"]["build"] = ["missing"]
        with self.assertRaises(ValueError):
            POLICY.convert_v1(invalid, {"codex":"c", "claude":"a"})
        invalid = source()
        invalid["lanes"]["build"]["effort"] = "turbo"
        with self.assertRaises(ValueError):
            POLICY.convert_v1(invalid, {"codex":"c", "claude":"a"})

    def test_paid_last_resort_is_not_silently_imported(self):
        invalid = source()
        invalid["last_resort"] = {"lane": "deep", "for": ["build"]}
        with self.assertRaisesRegex(ValueError, "last-resort"):
            POLICY.convert_v1(invalid, {"codex":"c", "claude":"a"})

    def test_scoped_skill_import_and_no_overwrite(self):
        result = POLICY.convert_v1(source(), {"codex":"c", "claude":"a"})
        body = "---\nname: custom\n---\nRun relevant regression checks."
        POLICY.add_skill(result, "custom", body, ["atlas"], ["review"])
        self.assertEqual(result["skills"]["custom"]["body"], body)
        self.assertEqual(result["skills"]["custom"]["projects"], ["atlas"])
        for name, projects, stages in [("custom", ["atlas"], ["review"]), ("project-check", ["atlas"], ["plan"]), ("new", [], ["plan"]), ("new", ["atlas"], ["verify"])]:
            with self.assertRaises(ValueError):
                POLICY.add_skill(result, name, body, projects, stages)

    def test_atomic_private_policy_and_symlink_refusal(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "dispatch-policy.json"
            POLICY.update_private(path, lambda current: {"version": 1})
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            POLICY.update_private(path, lambda current: {"version": current["version"] + 1})
            self.assertEqual(json.loads(path.read_text()), {"version": 2})
            target = Path(root) / "other.json"
            path.rename(target)
            path.symlink_to(target)
            with self.assertRaises(OSError):
                POLICY.update_private(path, lambda current: {})
            self.assertEqual(json.loads(target.read_text()), {"version": 2})
            path.unlink()
            target.chmod(0o644)
            target.rename(path)
            with self.assertRaises(ValueError):
                POLICY.update_private(path, lambda current: {})

    def test_multi_account_import_retains_order_and_model(self):
        result = POLICY.convert_v1(source(), {"codex": ["personal", "work"], "claude": ["claude-a", "claude-b"]})
        self.assertEqual(result["lanes"]["build"]["profile_id"], "personal")
        self.assertEqual(result["lanes"]["build"]["alternate_profiles"], ["work"])
        self.assertEqual(result["lanes"]["deep"]["alternate_profiles"], ["claude-b"])
        with self.assertRaises(ValueError):
            POLICY.convert_v1(source(), {"codex": ["duplicate", "duplicate"], "claude": "a"})

    def test_quota_upsert_preserves_unrelated_account_and_observation_time(self):
        result = POLICY.convert_v1(source(), {"codex": ["personal", "work"], "claude": "claude"})
        first = {"profile_id": "personal", "model": "writer", "window": "weekly", "remaining_percent": 5, "observed_at_ms": 1000, "resets_at_ms": 10000}
        second = {**first, "profile_id": "work", "remaining_percent": 80}
        POLICY.record_quota(result, [first, second], 2000)
        newer = {**first, "remaining_percent": 2, "observed_at_ms": 1500}
        POLICY.record_quota(result, [newer], 2000)
        self.assertEqual(result["quota"], [newer, second])
        POLICY.record_quota(result, [newer], 2000)  # same measurement is idempotent
        for invalid in [first, {**newer, "remaining_percent": 9}, {**newer, "observed_at_ms": 2001}, {**newer, "profile_id": "unknown"}, {**newer, "remaining_percent": True}]:
            with self.assertRaises(ValueError):
                POLICY.record_quota(result, [invalid], 2000)
        self.assertEqual(result["quota"], [newer, second])

    def test_skill_pack_is_atomic_scoped_and_compatible(self):
        result = POLICY.convert_v1(source(), {"codex": "c", "claude": "a"})
        pack_path = Path(__file__).resolve().parents[1] / "examples/v2-skill-pack.json"
        pack = json.loads(pack_path.read_text())
        imported = POLICY.add_skill_pack(result, pack, ["atlas"])
        self.assertEqual(result["skills"], {})
        self.assertEqual(len(imported["skills"]), len(pack["skills"]))
        self.assertTrue(all(s["projects"] == ["atlas"] for s in imported["skills"].values()))
        bad = {"schema": 1, "skills": [pack["skills"][0], {"name": "bad", "body": "x", "stages": ["verify"]}]}
        with self.assertRaises(ValueError):
            POLICY.add_skill_pack(result, bad, ["atlas"])
        self.assertEqual(result["skills"], {})
        with self.assertRaises(ValueError):
            POLICY.add_skill_pack(imported, pack, ["other"])
        self.assertEqual(POLICY.add_skill_pack(imported, pack, ["other"], replace=True)["skills"][pack["skills"][0]["name"]]["projects"], ["other"])

    def test_watcher_preserves_timestamps_and_rejects_bad_snapshots(self):
        with tempfile.TemporaryDirectory() as root:
            policy = Path(root) / "dispatch-policy.json"
            exporter = Path(root) / "quota.json"
            POLICY.update_private(policy, lambda _: POLICY.convert_v1(source(), {"codex": ["personal", "work"], "claude": "claude"}))
            observation = {"profile_id": "personal", "model": "writer", "window": "weekly", "remaining_percent": 7, "observed_at_ms": 1000}
            def write(row):
                exporter.write_text(json.dumps({"observations": [row]}))
                exporter.chmod(0o600)
            write(observation)
            digest, status = POLICY.poll_quota(policy, exporter, now_ms=2000)
            self.assertEqual(status, "imported")
            original = policy.read_bytes()
            self.assertEqual(POLICY.poll_quota(policy, exporter, digest, now_ms=3000), (digest, "unchanged"))
            self.assertEqual(policy.read_bytes(), original)
            for invalid in [{**observation, "observed_at_ms": 999}, {**observation, "observed_at_ms": 4000}, {**observation, "profile_id": "not-granted"}]:
                write(invalid)
                with self.assertRaises(ValueError):
                    POLICY.poll_quota(policy, exporter, digest, now_ms=3000)
                self.assertEqual(policy.read_bytes(), original)
            write({**observation, "observed_at_ms": 2500, "remaining_percent": 3})
            new_digest, status = POLICY.poll_quota(policy, exporter, digest, now_ms=3000)
            self.assertNotEqual(new_digest, digest)
            self.assertEqual(status, "imported")
            self.assertEqual(POLICY.read_json(policy, private=True)["quota"][0]["observed_at_ms"], 2500)
            exporter.chmod(0o644)
            with self.assertRaises(ValueError):
                POLICY.poll_quota(policy, exporter, new_digest, now_ms=3000)

    def test_public_state_directory_is_refused(self):
        with tempfile.TemporaryDirectory() as root:
            os.chmod(root, 0o755)
            with self.assertRaises(ValueError):
                POLICY.update_private(Path(root) / "dispatch-policy.json", lambda current: {})


if __name__ == "__main__":
    unittest.main()
