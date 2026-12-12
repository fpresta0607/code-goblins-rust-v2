import importlib.util
import io
import json
import os
import subprocess
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch


def load_script(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


CHECK = load_script("check-gate-results")
PREFLIGHT = load_script("production-preflight")
COMMIT = "a" * 40
RUN = "https://github.com/example/project/actions/runs/123"
JOB = RUN + "/job/456"
VERSIONS = {"Node": "24.1", "Git": "2.56", "Rust": "1.95", "Playwright": "1.63",
            "A2UI": "0.17", "Python": "3.12", "Chromium": "153.0"}


def fixture(gate="C02", test="browser:artifacts", **changes):
    return dict({"gate": gate, "test": test, "executed": 1, "skipped": 0, "result": "PASS",
                 "commit": COMMIT, "runner_image": "ubuntu-24.04 image 20261129.29.1",
                 "versions": VERSIONS, "label": "fixture", "job_url": JOB, "run_url": RUN}, **changes)


class GateResultsTests(unittest.TestCase):
    def setUp(self):
        self.job = {"html_url": JOB, "name": "Gate fixtures " + COMMIT,
                    "workflow_name": "Gate evidence", "conclusion": "success"}
        self.github = self.enterContext(patch.object(CHECK, "github", return_value=self.job))
        self.jobs = {"fixtures": JOB}

    def test_obligations_match_contract_and_require_shared_suites(self):
        self.assertEqual(CHECK.OBLIGATIONS.keys(), PREFLIGHT.EXPECTED)
        for gate, tests in CHECK.OBLIGATIONS.items():
            with self.subTest(gate=gate):
                self.assertTrue(tests)
                if gate.startswith("A"):
                    self.assertIn("daemon:ceo_under_load", tests)
                    self.assertIn("live-linux:live-gates-final", tests)
                if gate.startswith("H"):
                    self.assertIn("clean-wsl:bootstrap", tests)
                    self.assertIn("clean-wsl:existing-user", tests)
                    self.assertIn("signed-linux:package", tests)

    def test_cli_emits_only_candidates_accepted_by_preflight(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(CHECK, "check_main") as ancestry:
            path = Path(directory, "matrix.json")
            rows = [fixture("F05", test) for test in CHECK.OBLIGATIONS["F05"]]
            path.write_text(json.dumps(rows + [fixture()]), encoding="utf-8")
            arguments = ["--commit", COMMIT, "--job", "fixtures=" + JOB, "--gate", "F05", str(path)]
            with redirect_stdout(io.StringIO()) as output, redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(CHECK.main(arguments), 0)
            ancestry.assert_called_once_with(COMMIT)
            self.assertIn("Review", errors.getvalue())
            evidence = list(PREFLIGHT.passing_evidence(output.getvalue()))
            self.assertEqual([gate for gate, _ in evidence], ["F05"] * 5)
            self.assertIn("Fixture only", output.getvalue())
            self.assertIn("<" + JOB + ">", output.getvalue())
            self.github.assert_called_once_with("example/project/actions/jobs/456")

    def test_incomplete_or_duplicate_matrix_prints_no_partial_pass(self):
        rows = [fixture("F05", test) for test in CHECK.OBLIGATIONS["F05"]]
        for matrix in (rows[:-1], rows + [rows[0]], [], [None], [fixture()], {}):
            with self.subTest(matrix=type(matrix)), tempfile.TemporaryDirectory() as directory:
                path = Path(directory, "matrix.json")
                path.write_text(json.dumps(matrix), encoding="utf-8")
                with patch.object(CHECK, "check_main"), redirect_stdout(io.StringIO()) as output, redirect_stderr(io.StringIO()):
                    self.assertEqual(CHECK.main(["--commit", COMMIT, "--job", "fixtures=" + JOB,
                                                 "--gate", "F05", str(path)]), 1)
                    self.assertEqual(output.getvalue(), "")

    def test_refuses_altered_sha_unrelated_tests_missing_versions_and_nonexecution(self):
        for changes in (
            dict(commit="b" * 40), dict(commit=COMMIT[:7]), dict(test="browser:tiles"),
            dict(label="live"), dict(skipped=1), dict(skipped=False), dict(result="FAIL"),
            dict(executed=0), dict(executed=-1), dict(executed=True), dict(executed="1"),
            dict(versions={}), dict(versions={"Rust": "1.95"}), dict(runner_image="linux"),
            dict(versions=dict(VERSIONS, Git="2.56\nother")), dict(run_url=RUN + "0"),
            dict(job_url=JOB + "1"),
        ):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                CHECK.candidates([fixture(**changes)], "C02", COMMIT, self.jobs)
        self.github.assert_not_called()

    def test_refuses_expired_artifacts_even_if_supplied_as_reviewed_links(self):
        for url in (RUN + "/artifacts/888", JOB + "?expires=1", RUN, JOB + "/logs", JOB.replace("https", "http")):
            with self.subTest(url=url), self.assertRaises(ValueError):
                CHECK.candidates([fixture(job_url=url)], "C02", COMMIT, {"fixtures": url})
        self.github.assert_not_called()

    def test_unrelated_passing_job_and_stale_sha_in_job_name_are_not_proof(self):
        for change in (dict(name="linux"), dict(workflow_name="Other"), dict(html_url=JOB + "9"),
                       dict(name="Gate fixtures " + "b" * 40), dict(conclusion="skipped")):
            self.github.return_value = dict(self.job, **change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                CHECK.candidates([fixture()], "C02", COMMIT, self.jobs)

    def test_mixed_live_and_fixture_rows_cannot_share_a_job_or_replace_live_proof(self):
        rows = [fixture("A01", test) for test in CHECK.OBLIGATIONS["A01"]]
        jobs = dict(self.jobs, **{"live-linux": JOB})
        with self.assertRaises(ValueError):
            CHECK.candidates(rows, "A01", COMMIT, jobs)
        for row in rows:
            if row["test"].startswith("live-linux:"):
                row["label"] = "live"
        with self.assertRaises(ValueError):
            CHECK.candidates(rows, "A01", COMMIT, jobs)
        with self.assertRaises(ValueError):
            CHECK.candidates([r for r in rows if r["label"] == "fixture"], "A01", COMMIT, jobs)

    def test_a_green_fixture_job_cannot_be_relabelled_as_live_herdr(self):
        rows = [fixture("G02", "herdr:slot-admission", label="live")]
        jobs = {"herdr": JOB}
        with self.assertRaises(ValueError):
            CHECK.candidates(rows, "G02", COMMIT, jobs)
        self.github.return_value = dict(self.job, head_sha=COMMIT, workflow_name="V2 release validation",
                                        name="linux-candidate")
        lines = CHECK.candidates(rows, "G02", COMMIT, jobs)
        self.assertIn("Live herdr only", lines[0])
        self.github.return_value["head_sha"] = "b" * 40
        with self.assertRaises(ValueError):
            CHECK.candidates(rows, "G02", COMMIT, jobs)

    def test_fixture_dispatch_records_missing_suites_and_never_claims_live_runs(self):
        obligations = {"C02": {"browser:artifacts"}, "A01": {"core:missing", "live-linux:ceo-switch"}}
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            web = root / "apps/web"
            for package in ("@playwright/test", "@a2ui/react"):
                path = web / "node_modules" / package
                path.mkdir(parents=True)
                (path / "package.json").write_text('{"version":"1.0"}', encoding="utf-8")
            (web / "tests").mkdir()
            (web / "tests/artifacts.browser.mjs").touch()
            env = dict(GITHUB_REPOSITORY="example/project", GITHUB_RUN_ID="123", GITHUB_RUN_ATTEMPT="2",
                       ImageVersion="20261129.29.1", RUNNER_TEMP=directory)
            self.github.return_value = {"jobs": [self.job]}
            self.enterContext(patch.dict(os.environ, env))
            self.enterContext(patch.object(CHECK, "WEB", web))
            self.enterContext(patch.object(CHECK, "OBLIGATIONS", obligations))
            self.enterContext(patch.object(CHECK.subprocess, "check_output", side_effect=[
                COMMIT, "rustc 1.95.0", "git version 2.56", "v24.1", "153.0"]))
            process = subprocess.CompletedProcess([], 0, b"Artifacts browser check passed\nprivate output")
            with patch.object(CHECK.subprocess, "run", return_value=process), redirect_stdout(io.StringIO()):
                self.assertEqual(CHECK.main(["--commit", COMMIT, "--collect"]), 0)
            matrix = (root / "gate-results.json").read_text(encoding="utf-8")
            self.assertNotIn("private output", matrix)
            rows = json.loads(matrix)
            self.assertEqual([row["test"] for row in rows], ["browser:artifacts", "core:missing"])
            self.assertEqual(rows[0]["result"], "PASS")
            self.assertEqual(rows[1]["skipped"], 1)
            self.assertTrue(all(row["label"] == "fixture" for row in rows))
            with self.assertRaises(ValueError):
                CHECK.candidates(rows, "A01", COMMIT, self.jobs)

    def test_non_ancestor_and_shallow_history_are_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            def git(*args):
                return subprocess.check_output(["git", "-C", directory, *args], text=True).strip()

            git("init", "-q", "-b", "main")
            git("config", "user.name", "Fixture")
            git("config", "user.email", "fixture@example.invalid")
            git("config", "commit.gpgsign", "false")
            git("commit", "-q", "--allow-empty", "-m", "first")
            first = git("rev-parse", "HEAD")
            git("commit", "-q", "--allow-empty", "-m", "main")
            git("update-ref", "refs/remotes/origin/main", "HEAD")
            git("checkout", "-q", "-b", "side", first)
            git("commit", "-q", "--allow-empty", "-m", "side")
            side = git("rev-parse", "HEAD")
            with patch.dict(os.environ, GIT_DIR=str(Path(directory, ".git"))):
                CHECK.check_main(first)
                with self.assertRaisesRegex(ValueError, "not reachable"):
                    CHECK.check_main(side)
                Path(directory, ".git", "shallow").write_text(first + "\n", encoding="ascii")
                with self.assertRaisesRegex(ValueError, "full main history"):
                    CHECK.check_main(first)

    def test_named_only_integration_tests_use_exact_cargo_filters(self):
        process = subprocess.CompletedProcess([], 0, b"test first ... ok\ntest second ... ok")
        with patch.object(CHECK.subprocess, "run", return_value=process) as run, redirect_stdout(io.StringIO()):
            _, failed = CHECK.execute({"core:landing::first", "core:landing::second"})
        self.assertFalse(failed)
        self.assertEqual(run.call_args.args[0][-4:], ["--", "--exact", "first", "second"])

    def test_counts_need_actual_test_output(self):
        for test, output, expected in (
            ("core:landing", "test result: ok. 3 passed; 0 failed; 2 ignored; 0 measured", (3, 2)),
            ("daemon:api::name", "test other_name ... ok", (0, 0)),
            ("lib:module::name", "test module::name ... ignored, requires setup", (0, 1)),
            ("daemon:api::name", "test name ... ok", (1, 0)),
            ("browser:artifacts", "", (0, 0)),
            ("browser:artifacts", "Artifacts browser check passed\n1 skipped", (1, 1)),
            ("browser:artifacts", "Artifacts browser check passed in chromium", (1, 0)),
            ("browser:gallery", "Passed gallery button names\nPassed settings", (1, 0)),
            ("browser:shell", "Skipped test", (0, 1)),
            ("script:test_release_manifest", "Ran 5 tests in 0.5s\nOK (skipped=2)", (3, 2)),
            ("script:test_empty", "Ran 0 tests in 0.1s", (0, 0)),
        ):
            with self.subTest(test=test):
                self.assertEqual(CHECK.counts(test, output), expected)

    def test_collection_deduplicates_execution_and_withholds_raw_output(self):
        process = subprocess.CompletedProcess([], 0, b"private output\ntest name ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored;")
        with patch.object(CHECK.subprocess, "run", return_value=process) as run, redirect_stdout(io.StringIO()) as output:
            results, failed = CHECK.execute({"core:landing", "core:landing::name", "browser:missing-suite"})
        run.assert_called_once()
        self.assertFalse(failed)
        self.assertEqual(results["core:landing::name"]["executed"], 1)
        self.assertEqual(results["browser:missing-suite"], {"result": "FAIL", "executed": 0, "skipped": 1})
        self.assertNotIn("private output", output.getvalue() + json.dumps(results))

    def test_exit_zero_without_browser_completion_and_failed_process_are_rejected(self):
        for code, stdout in ((0, b""), (1, b"Artifacts browser check passed")):
            process = subprocess.CompletedProcess([], code, stdout)
            with patch.object(CHECK.subprocess, "run", return_value=process), redirect_stdout(io.StringIO()):
                results, failed = CHECK.execute({"browser:artifacts"})
            self.assertTrue(failed)
            self.assertEqual(results["browser:artifacts"]["result"], "FAIL")

    def test_a_skipped_test_is_a_failed_row_but_not_a_failed_collection(self):
        process = subprocess.CompletedProcess([], 0, b"test result: ok. 3 passed; 0 failed; 1 ignored;")
        with patch.object(CHECK.subprocess, "run", return_value=process), redirect_stdout(io.StringIO()):
            results, failed = CHECK.execute({"core:landing"})
        self.assertFalse(failed)
        self.assertEqual(results["core:landing"], {"result": "FAIL", "executed": 3, "skipped": 1})

    def test_collection_selects_exact_job_from_this_run_attempt(self):
        self.github.return_value = {"jobs": [dict(self.job, name="Other"), self.job]}
        with patch.dict(os.environ, GITHUB_RUN_ID="123", GITHUB_RUN_ATTEMPT="2"):
            self.assertEqual(CHECK.fixture_job("example/project", COMMIT), JOB)
            self.github.assert_called_once_with("example/project/actions/runs/123/attempts/2/jobs")
            self.github.return_value = {"jobs": [self.job, self.job]}
            with self.assertRaises(ValueError):
                CHECK.fixture_job("example/project", COMMIT)


class GitHubRequestTests(unittest.TestCase):
    def test_api_calls_carry_the_workflow_token_only_when_one_is_given(self):
        value = "workflow-token-placeholder"
        for environment, expected in (({"GITHUB_TOKEN": value}, f"Bearer {value}"), ({}, None)):
            with self.subTest(token=expected is not None), patch.dict(os.environ, environment, clear=True), \
                    patch.object(CHECK, "urlopen", return_value=io.BytesIO(b'{"jobs": []}')) as opened:
                self.assertEqual(CHECK.github("example/project/actions/jobs/456"), {"jobs": []})
                request = opened.call_args.args[0]
                self.assertEqual(request.full_url, "https://api.github.com/repos/example/project/actions/jobs/456")
                self.assertEqual(request.get_header("Authorization"), expected)

    def test_an_unavailable_job_names_its_cause(self):
        with patch.object(CHECK, "collect", side_effect=OSError("HTTP Error 403: rate limit exceeded")), \
                redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(CHECK.main(["--commit", COMMIT, "--collect"]), 1)
        self.assertIn("OSError: HTTP Error 403: rate limit exceeded", errors.getvalue())
