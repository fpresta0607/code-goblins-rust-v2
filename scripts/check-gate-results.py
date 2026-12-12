import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from urllib.request import Request, urlopen

from gate_obligations import HOSTED_JOBS, OBLIGATIONS

FIXTURES = {"core", "daemon", "lib", "update", "browser", "script"}
LIVE = {"embeddings", "herdr", "live-linux", "live-wsl", "publication",
        "signed-linux", "signed-windows", "signed-macos"}
SHA = re.compile(r"[0-9a-f]{40}")
JOB = re.compile(r"https://github.com/([\w.-]+/[\w.-]+)/actions/runs/([1-9][0-9]*)/job/([1-9][0-9]*)")
VERSION = re.compile(r"[A-Za-z0-9][A-Za-z0-9 ._()+:-]{0,119}")
PACKAGES = {"core": "goblins-core", "daemon": "goblinsd"}
WEB = Path("apps/web")


def check_main(commit):
    if not SHA.fullmatch(commit):
        raise ValueError("Expected the full lowercase commit SHA")
    if subprocess.check_output(["git", "rev-parse", "--is-shallow-repository"], text=True).strip() != "false":
        raise ValueError("Fetch full main history before checking evidence")
    if subprocess.run(["git", "merge-base", "--is-ancestor", commit, "origin/main"]).returncode:
        raise ValueError("Commit is not reachable from origin/main")


def github(resource):
    headers = {"Accept": "application/vnd.github+json"}
    if token := os.environ.get("GITHUB_TOKEN"):
        headers["Authorization"] = f"Bearer {token}"
    request = Request("https://api.github.com/repos/" + resource, headers=headers)
    with urlopen(request, timeout=30) as response:
        return json.load(response)


def fixture_job(repository, commit):
    run = os.environ["GITHUB_RUN_ID"]
    attempt = os.environ["GITHUB_RUN_ATTEMPT"]
    response = github(f"{repository}/actions/runs/{run}/attempts/{attempt}/jobs")
    expected = f"https://github.com/{repository}/actions/runs/{run}/job/"
    jobs = [job["html_url"] for job in response["jobs"]
            if job["name"] == f"Gate fixtures {commit}" and job["html_url"].startswith(expected)]
    if len(jobs) != 1 or not JOB.fullmatch(jobs[0]):
        raise ValueError("Cannot identify the current fixture job")
    return jobs[0]


def configuration(versions):
    if not isinstance(versions, dict) or not versions:
        raise ValueError("Missing versions")
    for name, version in versions.items():
        if (not re.fullmatch(r"[A-Za-z][A-Za-z0-9 ._-]{0,39}", name)
                or not isinstance(version, str) or not VERSION.fullmatch(version)
                or not re.search(r"[0-9]+\.[0-9]+", version)):
            raise ValueError("Invalid version metadata")
    return ", ".join(f"{name} {version}" for name, version in sorted(versions.items()))


def candidates(rows, gate, commit, jobs):
    required = OBLIGATIONS[gate]
    seen = set()
    lines = []
    sources = {}
    for row in rows:
        if not isinstance(row, dict) or row.get("gate") not in OBLIGATIONS:
            raise ValueError("Invalid gate row")
        if row["gate"] != gate:
            continue
        test = row["test"]
        if test not in required or test in seen:
            raise ValueError("Unexpected or duplicate test")
        seen.add(test)
        suite = test.partition(":")[0]
        run = "fixtures" if suite in FIXTURES else suite
        label = "live" if run in LIVE else "fixture"
        if row["commit"] != commit or row["label"] != label:
            raise ValueError(f"{test} has a stale commit or incorrect qualification label")
        count = row["executed"]
        if (type(count) is not int or count < 1 or type(row["skipped"]) is not int
                or row["skipped"] != 0 or row["result"] != "PASS"):
            raise ValueError(f"{test} failed, skipped or did not execute")
        url = row["job_url"]
        if not JOB.fullmatch(url) or row["run_url"] != url.rpartition("/job/")[0] or jobs.get(run) != url:
            raise ValueError(f"{test} needs its independently reviewed {run} job URL")
        platform = row["runner_image"]
        versions = configuration(row["versions"])
        if not VERSION.fullmatch(platform) or not re.search(r"\d", platform):
            raise ValueError("Missing runner image version")
        if run == "fixtures":
            if (not re.fullmatch(r"ubuntu-24\.04 image \d+(\.\d+)+", platform)
                    or not {"Rust", "Git", "Node", "Playwright", "Chromium", "Python", "A2UI"} <= row["versions"].keys()):
                raise ValueError("Incomplete hosted fixture configuration")
        source = (run, platform, versions)
        if sources.setdefault(url, source) != source:
            raise ValueError("Mixed runs or configurations in a job")
        limitation = "Fixture only, no live qualification" if label == "fixture" else f"Live {run} only"
        lines.append(f"- Evidence {gate} | PASS | {commit} | {platform} | {versions} | "
                     f"{test} ({count} executed, none skipped) | {limitation} | <{url}>")
    if seen != required:
        raise ValueError("Missing results for " + ", ".join(sorted(required - seen)))
    for url, (run, _, _) in sources.items():
        repository, _, job_id = JOB.fullmatch(url).groups()
        job = github(f"{repository}/actions/jobs/{job_id}")
        if not isinstance(job, dict) or job.get("html_url") != url or job.get("conclusion") != "success":
            raise ValueError("Invalid or unsuccessful job")
        if run == "fixtures":
            expected = ("Gate evidence", f"Gate fixtures {commit}")
        else:
            if job.get("head_sha") != commit:
                raise ValueError("Stale job commit")
            expected = HOSTED_JOBS.get(run, ("Gate evidence", run))
        if (job.get("workflow_name"), job.get("name", "").split(" / ")[0]) != expected:
            raise ValueError(f"Unrelated job for {run}")
    return lines


def command(test):
    suite, _, name = test.partition(":")
    if suite == "browser":
        path = f"tests/{name}.browser.mjs"
        return (["node", path], WEB) if (WEB / path).is_file() else None
    if suite == "script":
        path = f"{name}.py"
        if Path("scripts", path).is_file():
            return [sys.executable, "-m", "unittest", "discover", "-s", "scripts", "-p", path], "."
        return None
    cargo = ["cargo", "test", "--locked", "-p"]
    if suite == "lib":
        return cargo + ["goblins-core", "--lib", name, "--", "--exact"], "."
    if suite == "update":
        return cargo + ["goblins-desktop-update", "--lib"], "."
    package = PACKAGES[suite]
    tests = Path("crates", package, "tests")
    if (tests / f"{name}.rs").is_file() or (tests / name / "main.rs").is_file():
        return cargo + [package, "--test", name], "."


def counts(test, output):
    suite, _, name = test.partition(":")
    if suite == "browser":
        passed = re.search(r"(?im)^(?:passed |[^\n]*\bcheck passed\b|feature walk passed:)", output)
        skips = re.findall(r"(?im)^[ \t]*(?:(\d+) +)?(?:skip|skipped)\b", output)
        return int(bool(passed)), sum(int(count or 1) for count in skips)
    if suite == "script":
        ran = re.search(r"^Ran (\d+) tests? in ", output, re.M)
        skipped = re.search(r"skipped=(\d+)", output)
        skipped = int(skipped[1]) if skipped else 0
        return (int(ran[1]) if ran else 0) - skipped, skipped
    if suite == "lib" or "::" in name:
        exact = name if suite == "lib" else name.partition("::")[2]
        states = re.findall(rf"^test {re.escape(exact)} \.\.\. (ok|FAILED|ignored)\b", output, re.M)
        return states.count("ok") + states.count("FAILED"), states.count("ignored")
    totals = re.search(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;", output, re.M)
    return (int(totals[1]) + int(totals[2]), int(totals[3])) if totals else (0, 0)


def execute(tests):
    groups = {}
    for test in sorted(tests):
        key = test if test.startswith("lib:") else test.partition("::")[0]
        groups.setdefault(key, []).append(test)
    results = {}
    failed = False
    for key, members in groups.items():
        invocation = command(key)
        if invocation:
            args, directory = invocation
            if key not in members:
                args.extend(["--", "--exact", *(test.partition("::")[2] for test in members)])
            print("Running", *args, flush=True)
            process = subprocess.run(args, cwd=directory, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            output = process.stdout.decode(errors="replace")
        for test in members:
            count, skipped = counts(test, output) if invocation else (0, 1)
            passed = bool(invocation and process.returncode == 0 and count > 0 and skipped == 0)
            if invocation and (process.returncode != 0 or count == 0):
                failed = True
            result = "PASS" if passed else "FAIL"
            results[test] = dict(result=result, executed=count, skipped=skipped)
            print(f"{test} {result} executed={count} skipped={skipped}", flush=True)
    return results, failed


def collect(commit):
    if subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() != commit:
        raise ValueError("Checkout differs from requested commit")
    job = fixture_job(os.environ["GITHUB_REPOSITORY"], commit)
    image = os.environ["ImageVersion"]
    if not re.fullmatch(r"\d+(\.\d+)+", image):
        raise ValueError("Missing runner image")
    versions = {
        "Rust": subprocess.check_output(["rustc", "--version"], text=True).split()[1],
        "Git": subprocess.check_output(["git", "--version"], text=True).split()[2],
        "Python": sys.version.split()[0],
        "Node": subprocess.check_output(["node", "--version"], text=True).strip(),
        "Playwright": json.loads((WEB / "node_modules/@playwright/test/package.json").read_text())["version"],
        "A2UI": json.loads((WEB / "node_modules/@a2ui/react/package.json").read_text())["version"],
        "Chromium": subprocess.check_output([
            "node", "--input-type=module", "-e",
            "import { chromium } from '@playwright/test'; const browser = await chromium.launch(); "
            "console.log(browser.version()); await browser.close()"], cwd=WEB, text=True).strip(),
    }
    configuration(versions)
    tests = {test for group in OBLIGATIONS.values() for test in group if test.partition(":")[0] in FIXTURES}
    results, failed = execute(tests)
    rows = [
        dict(gate=gate, test=test, commit=commit, label="fixture", runner_image=f"ubuntu-24.04 image {image}",
             versions=versions, job_url=job, run_url=job.rpartition("/job/")[0], **results[test])
        for gate, required in OBLIGATIONS.items() for test in sorted(required & tests)
    ]
    path = Path(os.environ["RUNNER_TEMP"]) / "gate-results.json"
    with path.open("x", encoding="utf-8") as matrix:
        json.dump(rows, matrix, indent=2)
        matrix.write("\n")
    return int(failed)


def main(argv=None):
    parser = argparse.ArgumentParser(description="Collect fixtures or print candidate evidence for one gate after human link review.")
    parser.add_argument("--commit", required=True, help="Full tested SHA, independently obtained from the release line")
    parser.add_argument("--collect", action="store_true", help="Write a hosted fixture matrix, without producing evidence")
    parser.add_argument("--gate", choices=sorted(OBLIGATIONS))
    parser.add_argument("--job", action="append", default=[], help="Reviewed RUN=URL for this SHA, e.g. fixtures=... or live-linux=...")
    parser.add_argument("matrices", nargs="*", type=Path)
    args = parser.parse_args(argv)
    try:
        if args.collect:
            return collect(args.commit)
        if not args.gate or not args.matrices:
            parser.error("provide --gate and the result matrices")
        check_main(args.commit)
        jobs = dict(item.split("=", 1) for item in args.job)
        if len(jobs) != len(args.job):
            raise ValueError("Duplicate job binding")
        rows = []
        for path in args.matrices:
            matrix = json.loads(path.read_text(encoding="utf-8"))
            if not isinstance(matrix, list) or not matrix:
                raise ValueError("Expected a nonempty result matrix")
            rows.extend(matrix)
        lines = candidates(rows, args.gate, args.commit, jobs)
    except (KeyError, TypeError, OSError, subprocess.CalledProcessError) as error:
        print(f"Invalid matrix, unavailable job or incomplete repository: {type(error).__name__}: {error}",
              file=sys.stderr)
        return 1
    except ValueError as error:
        print(error, file=sys.stderr)
        return 1
    print("Candidates only. Review every linked result against the contract before recording.", file=sys.stderr)
    print(*lines, sep="\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
