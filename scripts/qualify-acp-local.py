#!/usr/bin/env python3
import argparse
import hashlib
import json
from pathlib import Path
import platform
import re
import subprocess
from uuid import UUID


STEPS = {"negotiate", "stream", "permission_tool", "cancel", "continue_session", "connector"}
DIGESTS = {"build_sha256", "adapter_sha256", "program_sha256", "launch_sha256"}


def evaluate(report, agent, version, account, build):
    if not isinstance(report, dict) or report.keys() != {
        "schema_version", "run_id", "source", "binding", "started_at_ms", "finished_at_ms",
        "continuation", "steps", "outcome",
    }:
        return False
    binding = report["binding"]
    if not isinstance(binding, dict) or binding.keys() != DIGESTS | {
        "registry_id", "adapter_version", "account_alias", "platform", "machine_id", "sdk_version", "scenario",
    }:
        return False
    return (
        type(report["schema_version"]) is int and report["schema_version"] == 1
        and report["source"] == "installed" and report["outcome"] == "passed"
        and report["continuation"] in ("load", "same_connection")
        and type(report["started_at_ms"]) is int and type(report["finished_at_ms"]) is int
        and 0 < report["started_at_ms"] <= report["finished_at_ms"]
        and report["steps"] == dict.fromkeys(STEPS, "passed")
        and binding["scenario"] == "acp-six-step-v1" and binding["sdk_version"] == "5.6.1"
        and binding["registry_id"] == agent and binding["adapter_version"] == version
        and binding["account_alias"] == account and binding["build_sha256"] == build
        and binding["platform"] == f"{platform.system().lower()}-{platform.machine()}"
        and all(isinstance(binding[key], str) and re.fullmatch("[0-9a-f]{64}", binding[key]) for key in DIGESTS)
        and all(isinstance(value, str) and re.fullmatch("[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}", value)
                for value in (report["run_id"], binding["machine_id"]))
    )


def main():
    parser = argparse.ArgumentParser(description="Qualify one installed ACP adapter through the owner controller.")
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--state-dir", type=Path, required=True)
    parser.add_argument("--agent", required=True)
    parser.add_argument("--agent-version", required=True)
    parser.add_argument("--account", required=True)
    parser.add_argument("--operation-id", required=True)
    parser.add_argument("--allow-provider-call", action="store_true")
    args = parser.parse_args()
    if not args.allow_provider_call:
        parser.error("explicit --allow-provider-call required")
    if not args.binary.is_absolute() or not args.state_dir.is_absolute():
        parser.error("absolute binary and state paths required")
    try:
        with args.binary.open("rb") as binary:
            build = hashlib.file_digest(binary, "sha256").hexdigest()
        result = subprocess.run(
            [str(args.binary), "--state-dir", str(args.state_dir), "acp-qualify", "--agent", args.agent,
             "--agent-version", args.agent_version, "--account", args.account, "--operation-id", args.operation_id,
             "--allow-provider-call"], capture_output=True, timeout=190, check=True)
        report = json.loads(result.stdout)
        if not evaluate(report, args.agent, args.agent_version, args.account, build):
            parser.exit(1, "No matching installed qualification passed.\n")
        path = args.state_dir / "qualifications" / f"{UUID(report['run_id'])}.json"
        if path.is_symlink() or path.stat().st_size > 16384 or json.loads(path.read_bytes()) != report:
            parser.exit(1, "The controller export does not match its receipt.\n")
        print(path)
        return 0
    except (OSError, ValueError, subprocess.SubprocessError):
        parser.exit(1, "Qualification refused or interrupted. Check the operation before retrying.\n")


if __name__ == "__main__":
    raise SystemExit(main())
