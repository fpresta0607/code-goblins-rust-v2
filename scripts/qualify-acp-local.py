#!/usr/bin/env python3
"""Run one explicit, subscription/account-backed ACP v1 prompt qualification.

Only run a trusted already-authenticated adapter on the authorized operator's
host. This is a challenge-response smoke, not proof of provider identity,
billing entitlement, workspace isolation, or durable Goblins task execution.
No automatic installation, login, retry or credential collection.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import stat
import subprocess
import tempfile
import time


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def evaluate(report, challenge):
    if not isinstance(report, dict) or report.get("protocol") != "acp-v1":
        return False
    events = report.get("events")
    if not isinstance(events, dict):
        return False
    text = events.get("assistant_text")
    return (
        report.get("stop_reason") == "end_turn"
        and isinstance(text, str) and text.strip() == challenge
        and type(events.get("message_chunks")) is int and events["message_chunks"] > 0
        and events.get("truncated") is False
        and events.get("denied_permissions") == 0
        and events.get("tool_calls") == 0
        and events.get("tool_updates") == 0
    )


def executable(path):
    if not path.is_absolute():
        raise ValueError("explicit absolute executable path required")
    path = path.resolve(strict=True)
    if not path.is_file() or not os.access(path, os.X_OK):
        raise ValueError("trusted installed executable required")
    return path


def private_receipt(path, report):
    parent = path.parent
    meta = parent.lstat()
    if (not path.is_absolute() or parent.resolve() != parent
            or not stat.S_ISDIR(meta.st_mode) or meta.st_uid != os.geteuid()
            or meta.st_mode & 0o077):
        raise ValueError("receipt requires an existing private absolute directory")
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "w") as file:
        json.dump(report, file, sort_keys=True, indent=2)
        file.write("\n")
        file.flush()
        os.fsync(file.fileno())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--source-commit", required=True, help="operator supplied provenance, not independently attested")
    parser.add_argument("--adapter-label", required=True)
    parser.add_argument("--account-label", required=True, help="local label only, never a token or password")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--timeout-seconds", type=int, default=120)
    parser.add_argument("--allow-provider-call", action="store_true")
    parser.add_argument("adapter", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if not args.allow_provider_call:
        parser.error("explicit --allow-provider-call required; the adapter may consume account allowance")
    argv = args.adapter[1:] if args.adapter and args.adapter[0] == "--" else args.adapter
    if not argv or not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", args.source_commit) or not 1 <= args.timeout_seconds <= 600:
        parser.error("exact commit, timeout 1-600 and trusted absolute adapter argv required")
    try:
        binary = executable(args.binary)
        adapter = executable(Path(argv[0]))
        if args.output.exists() or args.output.is_symlink():
            raise ValueError("receipt already exists; never overwrite evidence")
        # Validate and reserve the destination before consuming allowance.
        receipt = {"source_commit_declared": args.source_commit,
                   "binary_sha256": digest(binary), "adapter_executable_sha256": digest(adapter),
                   "adapter_label": args.adapter_label[:128], "account_label_declared": args.account_label[:128],
                   "scope": "single local ACP v1 challenge; provider/account identity declared by operator",
                   "outcome": "started_uncertain", "started_at_ms": int(time.time() * 1000)}
        private_receipt(args.output, receipt)
        challenge = "GOBLINS-" + secrets.token_hex(12)
        with tempfile.TemporaryDirectory(prefix="goblins-acp-qualification-") as folder:
            root = Path(folder)
            prompt = root / "challenge.txt"
            prompt.write_text("Reply with exactly " + challenge + ". Do not use tools, edit files or run commands.\n")
            try:
                result = subprocess.run(
                    [str(binary), "acp-qualify", "--cwd", str(root), "--prompt-file", str(prompt),
                     "--timeout-seconds", str(args.timeout_seconds), "--allow-provider-call",
                     "--", str(adapter), *argv[1:]],
                    capture_output=True, timeout=args.timeout_seconds + 10, check=False)
                report = json.loads(result.stdout) if result.returncode == 0 else {}
                passed = result.returncode == 0 and evaluate(report, challenge)
                receipt["outcome"] = "challenge_passed" if passed else "not_qualified"
            except (subprocess.TimeoutExpired, ValueError, OSError):
                receipt["outcome"] = "uncertain_do_not_retry"
        receipt["finished_at_ms"] = int(time.time() * 1000)
        # The initial intent is immutable. A separate result never erases it.
        result_path = args.output.with_name(args.output.name + ".result.json")
        private_receipt(result_path, receipt)
        print(receipt["outcome"])
        return 0 if receipt["outcome"] == "challenge_passed" else 1
    except (ValueError, OSError) as error:
        parser.exit(1, "Qualification refused or uncertain; inspect private receipt and host before retrying. " + str(error) + "\n")


if __name__ == "__main__":
    raise SystemExit(main())
