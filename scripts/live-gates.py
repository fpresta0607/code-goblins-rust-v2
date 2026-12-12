#!/usr/bin/env python3
"""Coordinate the two owner-only ACP checkpoints. Never enter sign-in data here.

Before booking the owner
  1. From the repository root run python3 scripts/live-gates.py --rehearse
     on the coordinator. This exercises both phases with the local ACP fixture.
     Use --directory with an empty private directory to retain example files.
     Fixture data never qualifies a build.
  2. Prepare the approved predecessor, isolated agent homes, three disposable
     Git projects with synthetic notes, rules, an image challenge and dirty work.
     Seed a distinct marker conversation per agent before the ACP transition.
     Prepare a reviewed non-starter registry entry and a freely runnable agent.
     Keep a clean Ubuntu desktop and a separate clean Windows host with WSL2.
     Reserve time for the approved retirement merge, checks and signing.
  3. Have the release operator prepare a private directory outside Git on the
     coordinator. Supply pre-removal.json from the independently verified build
     and installed agent inventory, following the rehearsal file's exact shape.
     Supply final.json only after signing. Use the same pinned SDK and six-step
     qualification revision. Use anonymous local aliases as shown, actual model
     IDs and fresh random installation tags. Retain the original tag for upgrade.
     Use a 12-hour window, UTC epoch seconds, lowercase SHA-256 digests and a
     full Git SHA. Hash links by logical name and target content, without paths.
     Never export machine or account IDs.
     Test the local controller and UI receipt exporters before owner sign-in.
     Each reads the numbered request, writes the matching numbered result once
     with its own observed binding, unique receipt digest and UTC epoch seconds.
     Transfer only these sanitized observations from the two installations.
     Harness item 8 runs all six steps. Harness item 9 exports each sanitized
     qualification to <phase>-NN-result.json beside its numbered request.
     For example, pre-removal-02-result.json holds the first qualification.
     Keep binding, request_id, receipt_sha256, observed, checks and measurements.
     Use the observed build, adapter, program, account alias, platform and scenario.
     For acp-six-step-v1, checks must contain exactly start, stream, tool_once,
     cancel, loaded_turn and connector, all true. Measurements must include
     cost_microusd, billing and qualified_until. The fixture uses this same format.
     A single challenge or manual pass cannot qualify.

Owner session (allow 3 to 4 hours plus approval, checks and signing)
  1. Have Claude Code, Codex, Pi with capped OpenRouter access, a second
     distinct Claude account, two approved models, a documented balance source,
     GitHub billing visibility and an approved remote OAuth connector ready.
     Keep credentials in the local product or provider's own sign-in screen.
  2. Run python3 scripts/live-gates.py --phase pre-removal --directory DIR.
     Follow each numbered instruction. Sign in only on the named installation.
     Approve one sign-in at a time, including the second Claude account.
     Press Enter after the local result is available. Stop with Ctrl+C if any
     effect is uncertain. Reconcile it locally before resuming the same command.
     Never repeat a dispatched action just because a receipt is missing.
  3. Keep the original homes and pending CEO wake intact. After pre-removal
     completes, wait for main approval, retirement, green checks and signing.
     Verify the frozen packages and have the operator supply final.json.
  4. Run python3 scripts/live-gates.py --phase final --directory DIR.
     Upgrade the original Ubuntu installation first. Follow the prompts on
     pristine Ubuntu and then native Windows with WSL2. Sign in separately.
     Approve only disposable project effects. Never copy a home or sign-in.
  5. Retain the completed results for review. A stopped, stale or incomplete
     session leaves the gate open. Start fresh if the session or build expires.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
CORE = ROOT / "crates/goblins-core"
FIXTURE = CORE / "tests/fixtures/acp_agent.py"
SKILLS = {row["entry"]: row["sha256"] for row in
          json.loads((CORE / "catalog/v1-skills.json").read_text())["procedures"]}
PRIMARY = ("claude-code", "codex", "pi")
ADAPTERS = {"claude-code": "claude-acp", "claude-second": "claude-acp",
            "codex": "codex-acp", "pi": "pi-acp"}
PHASES = ("pre-removal", "final")
INSTALLS = {"pre-removal": ("original",), "final": ("upgrade", "ubuntu", "windows")}
PLATFORMS = {"original": "live-linux", "upgrade": "live-linux",
             "ubuntu": "live-linux", "windows": "live-wsl"}
REVISION = "live-gates-v1"
QUALIFICATION = "start stream tool_once cancel loaded_turn connector"
SCENARIO_REQUIRED = "harness item 8 (qualification-scenario) requires all six successful ACP steps"
EXPORT_REQUIRED = "harness item 9 (qualification-records) requires the bound six-step receipt export"
DISCOVERY = "rules_in_git global_links one_line lazy_read scoped frozen no_ambient_grants"
CEO = "single_ceo single_wake scoped_notes"
SIGN_IN = "Sign in locally in Settings, probe the selected account and check the billing type."
QUALIFY = ("Use Qualify on the installed version. Approve the cheapest offered tool model within "
           "the cap. Close windows and answer the harmless scoped call once locally. "
           "Confirm cancellation, loaded second turn and one connector receipt.")
CLEAN = (
    ("setup", "Install the verified package on a blank host. Check dependency repair and Help. "
     "On Windows approve Prepare and confirm native launch into WSL2.", "signed pristine dependencies help native_engine"),
    ("accounts", "Sign in separately to the second account. Check isolated homes, correct callback, "
     "switch and revoke without affecting the first account.", "distinct isolated forwarded switched revoked"),
    ("protected-settings", "Sign in with OpenRouter alone for Pi in Settings. Check protected storage, "
     "one unlock, the eligible probes and a real Pi turn.", "protected masked eligible_probes pi_openrouter_only"),
    ("onboarding", "Finish the three cards, register the synthetic project, select the CEO and model. "
     "Relaunch. Check alerts, diagnostics, Settings and What's New.", "three_cards ready one_ceo persisted alerts diagnostics changes"),
    ("lifecycle", "Keep a draft and a turn through tray close, reopen and UI restart. "
     "Restart the controller and confirm safe engine stop.", "tray draft one_turn restart safe_stop"),
    ("rollback", "Exercise signed update, rejected signature and forced startup failure. "
     "Verify rollback to the frozen package and state.", "signed_update bad_signature_rejected restored"),
    ("recovery", "Back up the disposable installation, crash and restore locally. "
     "Remove only the test package and verify projects and unlanded work survive.", "backup crash restore uninstall preserved"),
)
TURNS = (
    ("effects", "Refuse an invalid request before launch. Disconnect after a separate accepted action. "
     "Confirm uncertainty blocks replay and fallback.", "invalid_refused ambiguous_held no_replay no_fallback"),
    ("permissions", "Leave Ask first pending for over 300 seconds with windows closed. Restart and "
     "answer once via the owner client. Race a second client, decline and cancel separate requests.",
     "closed restart one_call competing_refused decline cancel late_refused mismatch_refused"),
    ("model-effort", "Select offered model, mode and effort, resume and reject an unavailable choice.",
     "offered confirmed resumed unavailable_refused"),
    ("modes", "Check read-only Plan, scoped Standard and explicit full access on the disposable project. "
     "Toggle Ask first independently.", "plan standard explicit independent"),
    ("live-stream.browser.mjs", "Run node tests/live-stream.browser.mjs from apps/web on synthetic content. "
     "Observe incremental text, tool and terminal updates and plain fallback.", "incremental terminal fallback"),
    ("reconcile", "Disconnect two views around tool, helper and permission events. Compare replay to durable order.",
     "ordered unique scoped one_answer"),
    ("tool-activity", "Expand the tool row after reconnect. Check loading, failure, cancel, both themes and reduced motion.",
     "one_row loading failure cancel themes reduced_motion"),
    ("steer", "Edit, cancel and prioritize queued drafts across clients. Try Send now only if advertised.",
     "ordered one_boundary preserved"),
)
JOURNEYS = (
    ("claude-code", "assignment", "Assign work across three projects with one blocked quest. Check wakes and grouped recap.",
     "eligible blocked one_wake grouped"),
    ("codex", "design-playbook", "Select design, bug, feature and security graphs and one no-fit case. "
     "Restart before fan-in. Use free references, a different critic model and verify both themes in a browser.",
     "selection no_fit verified_heads rules_first free_sources different_model themes browser"),
    ("codex", "away", "Switch Away on and off in two clients across restart. Reconcile spend with Usage and the return report.",
     "one_decision holds ledger reconciled"),
    ("claude-code", "stall", "Pause and resume a dirty quest, then stall it and restart the controller.",
     "paused resumed dirty untracked stalled restarted"),
    ("codex", "transfer", "Transfer that quest, fence the prior writer, inspect the handoff and verify afresh.",
     "same_task same_worktree dirty untracked fenced notes no_grants verified"),
    ("claude-code", "remote-connector", "Sign in only on the approved connector's OAuth page. "
     "Exercise scoped calls on new and loaded sessions, revoke, then verify refusal.", "consent new loaded revoked"),
    ("claude-code", "allowance-routing", "Set a temporary floor around a fresh documented balance. "
     "Check reroute to the second account, capped spend and Actions billing, then restore the floor.",
     "fresh rerouted capped actions restored"),
    ("pi", "image-challenge", "Attach the unpredictable synthetic image and verify the returned visual marker.",
     "image_transport marker"),
    ("pi", "compaction", "Use advertised compaction mid-task. Restart, recover stowed notes once and continue under budget.",
     "advertised completed recovered_once under_budget"),
    ("codex", "preview", "Request the local site in chat, land a harmless edit and check preview reload.", "local reloaded"),
    ("codex", "generated-artifacts", "Generate a picture, file, chart and table. Reopen each tile after reload. "
     "Check provenance, themes, narrow layout and inert failures.", "picture file chart table digests restored themes narrow inert"),
)


def sequence(phase):
    install = INSTALLS[phase][0]
    for account in PRIMARY:
        if phase == "pre-removal":
            yield install, account, "sign-in", SIGN_IN, "signed_in probed"
        else:
            action = ("Upgrade the original homes once and restart." if account == PRIMARY[0] else
                      "Keep the upgraded homes and check this account.")
            yield install, account, "post-upgrade", action + " Verify ACP-only execution.", (
                "signed original_home acp_only restarted unknown_mapping_refused")
        yield install, account, "qualify", QUALIFY, QUALIFICATION
        yield install, account, "discovery", "Discover the catalog across CEO and approved worker stages. Check links and hashes.", DISCOVERY
        yield install, account, "session-continuity", "Recall the earlier synthetic marker in the original conversation without restating it.", "recalled same_home same_cwd same_session history preserved"
    if phase == "pre-removal":
        yield install, "claude-code", "ceo-start", "Leave one pending CEO wake with bounded project notes. Record the identity and rules.", CEO
        yield install, "codex", "ceo-switch", "Switch the same CEO to Codex and inspect the pending wake and notes.", CEO
        yield install, "codex", "ceo-restart", "Restart the controller. Check the same CEO, wake, rules and notes.", CEO
        return
    yield install, "codex", "ceo-upgrade", "Check the same pending CEO wake, identity, rules and notes after upgrade.", CEO
    yield install, "claude-code", "registry", ("Install and update through the registry. Check failed upgrade rollback and "
        "stale version refusal on direct and queued work. Leave OpenCode and Gemini CLI visibly unqualified."), (
        "one_press probed blocked_stale rollback opencode_unqualified gemini_unqualified")
    yield install, "non-starter", "qualify", "Install the approved local non-starter from the registry. " + QUALIFY, QUALIFICATION
    yield install, "non-starter", "quest", "Complete a harmless quest without an engine change.", "registry_only verified"
    yield install, "claude-second", "sign-in", SIGN_IN, "signed_in probed distinct isolated"
    yield install, "claude-second", "qualify", QUALIFY, QUALIFICATION
    for account in PRIMARY:
        for scenario, action, checks in TURNS:
            yield install, account, scenario, action, checks
    for account, scenario, action, checks in JOURNEYS:
        yield install, account, scenario, action, checks
    for install in ("ubuntu", "windows"):
        for scenario, action, checks in CLEAN:
            account = {"accounts": "claude-second", "protected-settings": "pi"}.get(scenario, "claude-code")
            yield install, account, scenario, action, checks
            if scenario == "setup":
                yield install, account, "sign-in", SIGN_IN, "signed_in probed"
                yield install, account, "qualify", QUALIFY, QUALIFICATION
            if scenario == "onboarding":
                yield install, account, "discovery", "Recheck Git rules and global skills after clean setup.", DISCOVERY


class GateError(ValueError):
    pass


def require(condition, message):
    if not condition:
        raise GateError(message)


def distinct(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate field")
    return result


def read(path):
    require(path.is_file() and not path.is_symlink() and path.stat().st_size <= 1024 * 1024,
            "missing, linked or oversized local result")
    return json.loads(path.read_bytes(), object_pairs_hook=distinct)


def write(path, value):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, sort_keys=True, indent=2)
        stream.write("\n")


def fields(value, keys, message="missing or unexpected fields"):
    require(isinstance(value, dict) and value.keys() == set(keys.split()), message)


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()


def check_hash(value, length=64):
    require(isinstance(value, str) and re.fullmatch(f"[a-f0-9]{{{length}}}", value), "invalid digest")


def version(value):
    require(isinstance(value, str) and len(value) <= 64 and
            re.fullmatch(r"[0-9]+(?:\.[0-9]+){1,3}(?:[-+][a-zA-Z0-9]+(?:[.-][a-zA-Z0-9]+)*)?", value),
            "expected a pinned numeric version")


def validate_plan(plan, phase, label):
    fields(plan, "label phase commit version expires installations")
    require(plan["phase"] == phase and plan["label"] == label, "wrong run type or phase")
    check_hash(plan["commit"], 40)
    version(plan["version"])
    require(type(plan["expires"]) is int and plan["expires"] > time.time(), "expired build")
    fields(plan["installations"], " ".join(INSTALLS[phase]))
    for install, host in plan["installations"].items():
        fields(host, "installation package_sha256 binary_sha256 agents")
        for name in ("installation", "package_sha256", "binary_sha256"):
            check_hash(host[name])
        accounts = {account for location, account, *_ in sequence(phase) if location == install}
        fields(host["agents"], " ".join(accounts))
        for account, agent in host["agents"].items():
            fields(agent, "adapter adapter_version adapter_sha256 program_version program_sha256 launch_sha256 model")
            if account == "non-starter":
                require(isinstance(agent["adapter"], str) and re.fullmatch(r"[a-z][a-z0-9-]{1,39}", agent["adapter"])
                        and agent["adapter"] not in {*ADAPTERS.values(), "gemini", "opencode"}, "starter reused")
            else:
                require(agent["adapter"] == ADAPTERS[account], "wrong registry adapter")
            for name in ("adapter_version", "program_version"):
                version(agent[name])
            for name in ("adapter_sha256", "program_sha256", "launch_sha256"):
                check_hash(agent[name])
            require((agent["model"] == "fixture") == (label == "fixture"), "mixed model provenance")
            require(isinstance(agent["model"], str) and
                    re.fullmatch(r"[a-z0-9][a-z0-9./:_-]{0,79}", agent["model"]), "invalid model")
    if phase == "final":
        old, clean, windows = (plan["installations"][name] for name in INSTALLS[phase])
        require(len({host["installation"] for host in (old, clean, windows)}) == 3, "reused clean installation")
        for key in ("package_sha256", "binary_sha256"):
            require(old[key] == clean[key], "mixed Ubuntu builds")


def binding(plan, session, step):
    install, account, scenario, _, _ = step
    host = plan["installations"][install]
    return {"session": session["id"], "revision": REVISION, "sdk": "5.6.1",
            "qualification_revision": "acp-six-step-v1",
            "label": plan["label"], "phase": plan["phase"], "commit": plan["commit"],
            "version": plan["version"], "package_sha256": host["package_sha256"],
            "binary_sha256": host["binary_sha256"], "installation": host["installation"],
            "platform": PLATFORMS[install], "account_alias": account, "scenario": scenario,
            **host["agents"][account]}


def measurements(scenario):
    if scenario == "qualify":
        return "cost_microusd billing qualified_until"
    if scenario == "discovery":
        return "skills rules_sha256 links_sha256"
    if scenario.startswith("ceo-"):
        return "ceo_sha256 wake_sha256 notes_sha256 rules_sha256 notes_bytes"
    if scenario == "session-continuity":
        return "provider_session_sha256 marker_sha256 cwd_sha256"
    if scenario == "permissions":
        return "pending_seconds"
    if scenario == "steer":
        return "advertised delivered"
    if scenario == "compaction":
        return "next_tokens budget_tokens"
    if scenario == "allowance-routing":
        return "remaining_percent floor_percent routed_alias"
    if scenario in ("stall", "transfer"):
        return "task_sha256 worktree_sha256"
    return ""


def validate_result(result, request, seen, continuity, now):
    target = request["binding"]
    scenario = target["scenario"]
    is_qualification = scenario == "qualify"
    export_error = EXPORT_REQUIRED if is_qualification else "missing or unexpected result fields"
    step_error = SCENARIO_REQUIRED if is_qualification else "failed or partial scenario"
    require(isinstance(result, dict), export_error)
    if is_qualification:
        require("outcome" not in result, SCENARIO_REQUIRED)
    checks = result.get("checks")
    require(isinstance(checks, dict), export_error)
    fields(checks, QUALIFICATION if is_qualification else request["checks"], step_error)
    require(all(value is True for value in checks.values()), step_error)
    fields(result, "binding request_id receipt_sha256 observed checks measurements", export_error)
    require(result["binding"] == target and result["request_id"] == request["request_id"],
            "wrong session, scenario, build or agent")
    receipt = result["receipt_sha256"]
    check_hash(receipt)
    require(receipt not in seen, "duplicate receipt")
    observed = result["observed"]
    require(type(observed) is int and request["issued"] <= observed <= now, "stale observation")
    account = target["account_alias"]
    data = result["measurements"]
    fields(data, measurements(scenario), export_error)
    for key, value in data.items():
        if key.endswith("_sha256"):
            check_hash(value)
    if scenario == "qualify":
        require(type(data["cost_microusd"]) is int and 0 <= data["cost_microusd"] < 10**12,
                "missing or invalid cost")
        billing = {"pi": "per-use", "non-starter": "local"}.get(account, "plan")
        require(data["billing"] == billing, "wrong billing")
        require(type(data["qualified_until"]) is int and data["qualified_until"] > now, "qualification expired")
    elif scenario == "permissions":
        require(type(data["pending_seconds"]) is int and data["pending_seconds"] > 300 and
                (target["label"] == "fixture" or observed - request["issued"] >= data["pending_seconds"]),
                "permission wait too short")
    elif scenario == "steer":
        require(type(data["advertised"]) is bool and
                data["delivered"] == ("steered" if data["advertised"] else "queued"), "unproved steer")
    elif scenario == "compaction":
        require(type(data["next_tokens"]) is int and type(data["budget_tokens"]) is int and
                0 < data["next_tokens"] < data["budget_tokens"], "next prompt exceeds budget")
    elif scenario == "allowance-routing":
        require(type(data["remaining_percent"]) is int and type(data["floor_percent"]) is int and
                0 < data["remaining_percent"] <= data["floor_percent"] <= 100 and
                data["routed_alias"] == "claude-second", "real floor reroute missing")
    elif scenario == "discovery":
        require(data["skills"] == SKILLS, "missing, changed or duplicate procedure")
        require(continuity.setdefault("rules", data["rules_sha256"]) == data["rules_sha256"], "rules changed")
        key = ("links", account)
        require(continuity.setdefault(key, data) == data, "shared links changed")
    elif scenario.startswith("ceo-"):
        require(type(data["notes_bytes"]) is int and 0 < data["notes_bytes"] <= 4096, "unbounded notes")
        require(data["rules_sha256"] == continuity["rules"] and continuity.setdefault("ceo", data) == data,
                "CEO identity, pending wake, rules or notes changed")
    elif scenario == "session-continuity":
        require(continuity.setdefault(("marker", account), data) == data, "provider session changed")
    elif scenario in ("stall", "transfer"):
        require(continuity.setdefault("handoff", data) == data, "quest or worktree changed")
    seen.add(receipt)


def fixture_turn(mode):
    methods = ["initialize", "session/load" if mode in ("resume", "config-resume") else "session/new", "session/prompt"]
    params = {"sessionId": "saved-acp", "mcpServers": [],
              "prompt": [{"type": "text", "text": "private prompt\nwith a second line"}]}
    frames = [{"jsonrpc": "2.0", "method": method, "id": index, "params": params}
              for index, method in enumerate(methods)]
    if mode == "files-image":
        params["prompt"].append({"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo="})
    if mode == "config-resume":
        for index, (option, value) in enumerate((("fixture-model", "chosen"), ("fixture-effort", "high"))):
            frames.insert(2 + index, {"jsonrpc": "2.0", "id": 3 + index, "method": "session/set_config_option",
                                      "params": {"sessionId": "saved-acp", "configId": option, "value": value}})
    if mode == "cancel":
        frames.append({"jsonrpc": "2.0", "method": "session/cancel", "params": params})
    if mode in ("resume", "config-resume"):
        frames.append({"jsonrpc": "2.0", "id": 111, "result": {"outcome": {"outcome": "cancelled"}}})
    with tempfile.TemporaryDirectory() as folder:
        for turn in range(2 if mode == "usage" else 1):
            if turn:
                frames[1]["method"] = "session/load"
            completed = subprocess.run(
                [sys.executable, "-I", str(FIXTURE), mode], cwd=folder, env={},
                input="".join(json.dumps(frame) + "\n" for frame in frames), text=True,
                capture_output=True, timeout=15, check=True)
            messages = [json.loads(line) for line in completed.stdout.splitlines()]
            require(messages[0]["result"]["protocolVersion"] == 1 and
                    messages[-1]["result"]["stopReason"] == ("cancelled" if mode == "cancel" else "end_turn"),
                    "fixture turn failed")
    setup = next(index for index, message in enumerate(messages) if message.get("id") == 1 and "result" in message)
    updates = [message["params"]["update"] for message in messages[setup + 1:]
               if message.get("method") == "session/update" and message["params"]["sessionId"] == "saved-acp"]
    if mode == "files-image":
        echoed = json.loads(updates[0]["content"]["text"])
        require(echoed["blocks"] == params["prompt"], "image block lost")
    return updates


def fixture_result(request):
    target = request["binding"]
    require(target["label"] == "fixture", "fixture cannot produce live evidence")
    scenario = target["scenario"]
    mode = {"compaction": "usage", "session-continuity": "resume", "generated-artifacts": "shows",
            "model-effort": "config-resume", "image-challenge": "files-image"}.get(scenario, "updates")
    updates = fixture_turn(mode)
    kinds = {update["sessionUpdate"] for update in updates}
    if scenario == "compaction":
        require(any(update["sessionUpdate"] == "compaction_update" and update["status"] == "completed"
                    for update in updates), "fixture compaction missing")
    else:
        require("agent_message_chunk" in kinds, "fixture failed to stream")
    if scenario in ("qualify", "generated-artifacts"):
        require("tool_call_update" in kinds, "fixture tool artifact missing")
    if scenario == "qualify":
        fixture_turn("cancel")
        resumed = fixture_turn("resume")
        require(any(event["sessionUpdate"] == "agent_message_chunk" for event in resumed), "fixture reload missing")
    billing = {"pi": "per-use", "non-starter": "local"}.get(target["account_alias"], "plan")
    sample = {"remaining_percent": 37, "floor_percent": 38, "routed_alias": "claude-second",
              "next_tokens": 2000, "budget_tokens": 200000, "skills": SKILLS, "notes_bytes": 256, "pending_seconds": 301,
              "cost_microusd": 0, "billing": billing,
              "qualified_until": request["issued"] + 3600, "advertised": False, "delivered": "queued"}
    data = {key: sample.get(key, digest(key)) for key in measurements(scenario).split()}
    checks = QUALIFICATION if scenario == "qualify" else request["checks"]
    return {"binding": target, "request_id": request["request_id"], "observed": int(time.time()),
            "receipt_sha256": digest(request["request_id"]), "measurements": data,
            "checks": dict.fromkeys(checks.split(), True)}


def fixture_plan(phase):
    hosts = {}
    for install in INSTALLS[phase]:
        platform = PLATFORMS[install]
        identity = "original" if install == "upgrade" else install
        agents = {}
        for location, account, *_ in sequence(phase):
            if location == install:
                adapter = ADAPTERS.get(account, "local-agent")
                agents[account] = {"adapter": adapter, "model": "fixture",
                                   "adapter_version": "1.0", "program_version": "1.0",
                                   "adapter_sha256": digest(adapter),
                                   "program_sha256": digest("program" + adapter),
                                   "launch_sha256": digest(account)}
        hosts[install] = {"installation": digest(identity), "agents": agents,
                          "package_sha256": digest(phase + platform),
                          "binary_sha256": digest(phase + platform + "engine")}
    return {"label": "fixture", "phase": phase, "commit": digest(phase)[:40],
            "version": "1.0" if phase == PHASES[0] else "2.0",
            "expires": int(time.time()) + 3600, "installations": hosts}


def fingerprint(value):
    return digest(json.dumps(value, sort_keys=True))


def run(folder, phase, label):
    require(folder.is_dir(), f"missing coordinator directory and receipts. {EXPORT_REQUIRED}")
    require(not folder.is_symlink() and not folder.resolve().is_relative_to(ROOT),
            "use a private directory outside the repository")
    if os.name == "posix":
        require(folder.stat().st_uid == os.geteuid() and not folder.stat().st_mode & 0o077,
                "session directory must be private")
    phases = PHASES if phase == "final" else PHASES[:1]
    plans = {}
    for checkpoint in phases:
        plan_path = folder / f"{checkpoint}.json"
        require(plan_path.exists(), f"missing {plan_path.name} build pins. {EXPORT_REQUIRED}")
        plan = read(plan_path)
        validate_plan(plan, checkpoint, label)
        plans[checkpoint] = plan
    if phase == "final":
        before = plans["pre-removal"]
        after = plans["final"]
        original = before["installations"]["original"]
        upgrade = after["installations"]["upgrade"]
        require(original["installation"] == upgrade["installation"] and
                original["binary_sha256"] != upgrade["binary_sha256"] and before["commit"] != after["commit"],
                "expected a new candidate on the original installation")
    session_file = folder / "session.json"
    if not session_file.exists():
        require(phase == PHASES[0], f"missing pre-removal checkpoint. {EXPORT_REQUIRED}")
        write(session_file, {"id": secrets.token_hex(16), "started": int(time.time()), "label": label})
    session = read(session_file)
    fields(session, "id started label")
    check_hash(session["id"], 32)
    require(session["label"] == label and type(session["started"]) is int, "mixed session")
    deadline = min(plan["expires"] for plan in plans.values())
    deadline = min(deadline, session["started"] + 43200)
    seen = set()
    continuity = {}
    rows = []
    last = session["started"]
    for checkpoint, plan in plans.items():
        complete = folder / f"{checkpoint}-complete.json"
        sealed = complete.exists()
        require(sealed or checkpoint == phase, f"missing pre-removal checkpoint. {EXPORT_REQUIRED}")
        steps = list(sequence(checkpoint))
        ordered = [f"{checkpoint}-{number:02d}-{kind}.json"
                   for number in range(1, len(steps) + 1) for kind in ("request", "result")]
        present = {path.name for path in folder.glob(f"{checkpoint}-*.json") if path != complete}
        expected_files = ordered if sealed else ordered[:len(present)]
        for index, name in enumerate(expected_files):
            if name not in present:
                if name.endswith("-result.json") and steps[index // 2][2] == "qualify":
                    raise GateError(f"missing completed result {name}. {EXPORT_REQUIRED}")
                raise GateError("missing completed result or out-of-order receipt")
        require(present == set(expected_files), "extra receipt")
        for number, step in enumerate(steps, 1):
            install, account, scenario, action, checks = step
            prefix = f"{checkpoint}-{number:02d}"
            request_path = folder / f"{prefix}-request.json"
            result_path = folder / f"{prefix}-result.json"
            expected = {"binding": binding(plan, session, step), "checks": checks,
                        "measurements": measurements(scenario), "plan_sha256": fingerprint(plan),
                        "previous": fingerprint(rows[-1]) if rows else None}
            now = int(time.time())
            require(session["started"] <= now < deadline,
                    "expired session or build")
            is_new = not request_path.exists()
            if is_new:
                require(not sealed and not result_path.exists(), "missing request or unsolicited result")
                write(request_path, dict(expected, request_id=secrets.token_hex(16), issued=now))
            request = read(request_path)
            fields(request, "binding checks measurements plan_sha256 previous request_id issued")
            check_hash(request["request_id"], 32)
            require(all(request[key] == value for key, value in expected.items()) and
                    type(request["issued"]) is int and last <= request["issued"] <= now,
                    "changed request or out-of-order checkpoint")
            if not result_path.exists():
                require(not sealed, "missing completed result")
                print(f"{prefix}  {install} / {account} / {scenario}", flush=True)
                if label == "fixture":
                    write(result_path, fixture_result(request))
                else:
                    print(action if is_new else "Pending action. Reconcile locally before continuing. " + action)
                    try:
                        input("Wait for the local result, then press Enter here. Never enter credentials. ")
                    except EOFError:
                        if scenario != "qualify":
                            raise
            if scenario == "qualify":
                require(result_path.is_file(), f"missing {result_path.name}. {EXPORT_REQUIRED}")
            try:
                result = read(result_path)
                validate_result(result, request, seen, continuity, int(time.time()))
            except GateError as error:
                raise GateError(f"{result_path.name} failed validation. {error}") from None
            except (OSError, ValueError, RecursionError):
                if scenario == "qualify":
                    raise GateError(f"cannot read {result_path.name}. {EXPORT_REQUIRED}") from None
                raise
            if scenario == "qualify":
                deadline = min(deadline, result["measurements"]["qualified_until"])
            rows.append(result)
            last = result["observed"]
        report = {"session": session["id"], "label": label, "phase": checkpoint,
                  "plan_sha256": fingerprint(plan), "observations": rows}
        require({path.name for path in folder.glob(f"{checkpoint}-*.json") if path != complete}
                == set(ordered), "incomplete or duplicate results")
        if sealed:
            require(read(complete) == report, "completed checkpoint changed")
        else:
            require(time.time() < deadline, "run expired before completion")
            write(complete, report)
    return rows


def rehearse(folder):
    require(not any(folder.iterdir()), "rehearsal needs an empty private directory")
    for phase in PHASES:
        write(folder / f"{phase}.json", fixture_plan(phase))
        results = run(folder, phase, "fixture")
    print(f"Fixture only. Rehearsed {len(results)} observations. No live evidence.")


def main():
    instructions = "\n".join(
        f"{phase}-{number:02d}  {install} / {account} / {scenario}\n  {action}"
        for phase in PHASES
        for number, (install, account, scenario, action, _) in enumerate(sequence(phase), 1)
    )
    parser = argparse.ArgumentParser(description=__doc__, epilog=instructions,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--phase", choices=PHASES)
    mode.add_argument("--rehearse", action="store_true", help="exercise the entire sequence offline")
    parser.add_argument("--directory", type=Path, help="private coordinator directory outside Git")
    args = parser.parse_args()
    try:
        if args.rehearse:
            if args.directory:
                rehearse(args.directory)
            else:
                with tempfile.TemporaryDirectory() as directory:
                    rehearse(Path(directory))
        else:
            require(not os.environ.get("CI") and not os.environ.get("GITHUB_ACTIONS"), "no live runs on CI")
            folder = args.directory or Path.home() / ".goblins-live"
            results = run(folder, args.phase, "live")
            print(f"{args.phase} complete. {len(results)} observations await independent review.")
    except GateError as error:
        parser.exit(1, f"Stopped. {error}. No automatic retry.\n")
    except (OSError, EOFError, KeyboardInterrupt, subprocess.SubprocessError, ValueError, RecursionError):
        parser.exit(1, "Stopped. Check the last request, local receipts, expiry and build pins. No automatic retry.\n")


if __name__ == "__main__":
    main()
