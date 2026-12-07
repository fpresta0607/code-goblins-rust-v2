#!/usr/bin/env python3
"""Owner-side V1 routing and portable SKILL.md import for the V2 controller.

This writes only a private policy file; it does not execute skills, call a
provider, create an account or dispatch a task. Linux/macOS/WSL only.
"""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import tempfile
import time

MAX_POLICY = 512 * 1024
MAX_SKILL = 16 * 1024
STAGES = {"plan", "implement", "repair", "review"}
BUILTINS = {"project-check", "implementation-hygiene", "independent-review"}


def safe_id(value):
    return isinstance(value, str) and value not in (".", "..") and bool(re.fullmatch(r"[A-Za-z0-9_.-]{1,96}", value))


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_regular(path, limit, private=False):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        meta = os.fstat(stream.fileno())
        require(stat.S_ISREG(meta.st_mode), "expected a regular file")
        if private:
            require(meta.st_uid == os.geteuid() and not meta.st_mode & 0o077, "policy must be private and owned by this user")
        data = stream.read(limit + 1)
        require(len(data) <= limit, "input exceeds its size limit")
        return data


def read_json(path, private=False):
    value = json.loads(read_regular(path, MAX_POLICY, private).decode("utf-8"))
    require(isinstance(value, dict), "expected a JSON object")
    return value


def convert_v1(source, profiles):
    """Translate supported policy semantics, failing rather than inventing a lane."""
    last_resort = source.get("last_resort") or {}
    require(isinstance(last_resort, dict) and not last_resort.get("lane"), "active V1 paid last-resort routing needs explicit V2 budget policy; remove it from the import copy")
    old = source.get("lanes", {})
    require(isinstance(old, dict) and 0 < len(old) <= 64, "expected 1-64 V1 lanes")
    lanes = {}
    for name, lane in old.items():
        require(safe_id(name) and isinstance(lane, dict), "invalid V1 lane")
        harness = lane.get("harness")
        require(harness in profiles, f"map harness {harness!r} to a V2 account profile explicitly")
        model = lane.get("model")
        require(isinstance(model, str) and 0 < len(model.encode()) <= 256 and model.strip() and model != "default" and "\0" not in model, f"lane {name} needs an explicit model")
        effort = lane.get("effort")
        require(effort in (None, "", "low", "medium", "high", "xhigh"), f"unsupported effort in lane {name}")
        require(not effort or harness in ("codex", "claude"), f"effort for {harness} is not qualified; remove it explicitly before import")
        accounts = profiles[harness]
        if isinstance(accounts, str):
            accounts = [accounts]
        require(isinstance(accounts, list) and 1 <= len(accounts) <= 17 and all(safe_id(account) for account in accounts) and len(set(accounts)) == len(accounts), "invalid account pool")
        lanes[name] = {"profile_id": accounts[0], "model": model}
        if len(accounts) > 1:
            lanes[name]["alternate_profiles"] = accounts[1:]
        if effort:
            lanes[name]["effort"] = effort
    default = source.get("default_lane")
    deep = source.get("escalate_to")
    review = source.get("review_lane") or ("verification" if "verification" in lanes else None)
    require(all(isinstance(n, str) and n in lanes for n in (default, deep, review)), "V1 policy needs default, escalation and independent review lanes")
    floor = source.get("start_floor_percent", 10)
    require(type(floor) is int and 0 <= floor <= 100, "invalid allowance reserve")

    def names(values):
        require(isinstance(values, list) and len(values) <= 64 and all(isinstance(v, str) and v in lanes for v in values), "unknown lane reference")
        return list(dict.fromkeys(values))

    fallbacks = {}
    for name, order in source.get("fallbacks", {}).items():
        require(name in lanes, "unknown fallback lead")
        fallbacks[name] = names(order)
    roles = {}
    for name, role in source.get("roles", {}).items():
        require(name in lanes and isinstance(role, dict), "unknown role lead")
        # V2 has a deterministic test gate rather than a verifier agent. V1's
        # review and verify lanes can both be candidates for the independent
        # review, but never replace that gate. No native subagent API is assumed.
        roles[name] = {"implement": names(role.get("implement", [])),
                       "repair": names(role.get("fix", [])),
                       "review": names(role.get("review", [])) + names(role.get("verify", []))}
        roles[name]["review"] = names(roles[name]["review"])
    result = {"default_lane": default, "escalation_lane": deep, "review_lane": review,
              "lanes": lanes, "fallbacks": fallbacks, "roles": roles,
              "start_floor_percent": floor, "quota_max_age_seconds": 300, "quota": [], "skills": {}}
    if "mechanical" in lanes:
        result["mechanical_lane"] = "mechanical"
    return result


def add_skill(policy, name, body, projects, stages, replace=False):
    require(safe_id(name) and name not in BUILTINS, "invalid or built-in skill name")
    require(isinstance(body, str) and body.strip() and "\0" not in body and len(body.encode("utf-8")) <= MAX_SKILL, "invalid or oversized skill body")
    require(0 < len(projects) <= 64 and all(p == "*" or safe_id(p) for p in projects), "explicit valid project scope required")
    require(0 < len(stages) <= 4 and all(s in STAGES for s in stages), "invalid agent stage; deterministic verification cannot load a skill")
    require(isinstance(policy.get("lanes"), dict) and bool(policy["lanes"]), "configure routing before importing skills")
    skills = policy.setdefault("skills", {})
    require(isinstance(skills, dict), "invalid existing skills map")
    require(name not in skills or replace, "skill already exists; use --replace deliberately")
    require(len(skills) < 64 or name in skills, "too many skills")
    skills[name] = {"body": body, "projects": list(dict.fromkeys(projects)), "stages": list(dict.fromkeys(stages))}
    return policy


def add_skill_pack(policy, pack, projects, replace=False):
    """All-or-nothing import of explicitly reviewed portable task instructions.

    A pack cannot grant new tools, infer project scope, or load references.
    """
    require(isinstance(pack, dict) and set(pack) == {"schema", "skills"} and type(pack["schema"]) is int and pack["schema"] == 1, "unsupported skill pack schema")
    entries = pack["skills"]
    require(isinstance(entries, list) and 0 < len(entries) <= 32, "expected 1-32 reviewed skills")
    require(all(isinstance(entry, dict) and set(entry) == {"name", "body", "stages"} and safe_id(entry["name"]) for entry in entries), "invalid skill entry")
    require(len({entry["name"] for entry in entries}) == len(entries), "duplicate skill pack name")
    # Do not mutate the supplied policy on any validation failure.
    staged = json.loads(json.dumps(policy))
    for entry in entries:
        require(isinstance(entry["stages"], list), "expected explicit stages list")
        add_skill(staged, entry["name"], entry["body"], projects, entry["stages"], replace)
    return staged


def record_quota(policy, incoming, now_ms):
    """Upsert exact account/model/window observations from a trusted exporter.

    This does not query providers or infer missing percentages. The exporter
    must supply its actual observed/reset timestamps, not the import time.
    """
    require(isinstance(incoming, list) and 0 < len(incoming) <= 512, "expected 1-512 quota observations")
    eligible = set()
    for lane in policy.get("lanes", {}).values():
        for profile in [lane["profile_id"], *lane.get("alternate_profiles", [])]:
            eligible.add((profile, lane["model"].lower()))
    def identity(row):
        return (row["profile_id"], row["model"].lower(), row["window"])
    def validate(row):
        required = {"profile_id", "model", "window", "remaining_percent", "observed_at_ms"}
        require(isinstance(row, dict) and required <= row.keys() <= required | {"resets_at_ms"}, "invalid quota observation fields")
        require(safe_id(row["profile_id"]) and isinstance(row["model"], str) and 0 < len(row["model"].encode()) <= 256 and safe_id(row["window"]), "invalid quota identity")
        require(type(row["remaining_percent"]) is int and 0 <= row["remaining_percent"] <= 100 and type(row["observed_at_ms"]) is int and 0 <= row["observed_at_ms"] <= now_ms, "invalid or future quota measurement")
        reset = row.get("resets_at_ms")
        require(reset is None or type(reset) is int and reset > row["observed_at_ms"], "invalid reset time")
        require(identity(row)[:2] in eligible, "quota observation is not for a configured account/model")
    existing = {}
    for row in policy.get("quota", []):
        validate(row)
        require(identity(row) not in existing, "duplicate stored quota observation")
        existing[identity(row)] = row
    seen = set()
    for row in incoming:
        validate(row)
        key = identity(row)
        require(key not in seen, "duplicate incoming quota observation")
        seen.add(key)
        previous = existing.get(key)
        require(previous is None or row["observed_at_ms"] > previous["observed_at_ms"] or row == previous, "refusing stale or conflicting quota observation")
        existing[key] = row
    require(len(existing) <= 512, "quota observation limit exceeded")
    policy["quota"] = [existing[key] for key in sorted(existing)]
    return policy


def update_private(path, update):
    require(path.name == "dispatch-policy.json", "expected the controller's dispatch-policy.json")
    parent = path.parent.resolve(strict=True)
    meta = parent.stat()
    require(stat.S_ISDIR(meta.st_mode) and meta.st_uid == os.geteuid() and not meta.st_mode & 0o077, "controller state directory must be private and owned by this user")
    path = parent / path.name
    lock = parent / ".dispatch-policy.lock"
    fd = os.open(lock, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK, 0o600)
    with os.fdopen(fd, "rb+") as handle:
        meta = os.fstat(handle.fileno())
        require(stat.S_ISREG(meta.st_mode) and meta.st_uid == os.geteuid() and not meta.st_mode & 0o077, "invalid private policy lock")
        fcntl.flock(handle, fcntl.LOCK_EX)
        try:
            existing = read_json(path, private=True)
        except FileNotFoundError:
            existing = None
        content = (json.dumps(update(existing), ensure_ascii=False, indent=2) + "\n").encode("utf-8")
        require(len(content) <= MAX_POLICY, "policy exceeds its size limit")
        with tempfile.NamedTemporaryFile(dir=parent, prefix=".dispatch-policy-", delete=False) as tmp:
            temp = Path(tmp.name)
            try:
                os.fchmod(tmp.fileno(), 0o600)
                tmp.write(content)
                tmp.flush()
                os.fsync(tmp.fileno())
                os.replace(temp, path)
            finally:
                temp.unlink(missing_ok=True)



def poll_quota(policy_path, source_path, previous_digest=None, now_ms=None):
    """Import a private exporter snapshot without refreshing its timestamps.

    Missing, malformed, stale, or conflicting snapshots never fabricate quota
    or replace accepted measurements. An unchanged snapshot does not rewrite
    the policy. The caller keeps its last accepted digest only on success.
    """
    data = read_regular(source_path, MAX_POLICY, private=True)
    digest = hashlib.sha256(data).hexdigest()
    if digest == previous_digest:
        return digest, "unchanged"
    source = json.loads(data.decode("utf-8"))
    require(isinstance(source, dict) and set(source) == {"observations"}, "expected observations object")
    observed_now = int(time.time() * 1000) if now_ms is None else now_ms

    def update(existing):
        require(existing is not None, "configure routing first")
        return record_quota(existing, source["observations"], observed_now)

    update_private(policy_path, update)
    return digest, "imported"


def watch_quota(policy_path, source_path, interval, once=False):
    require(5 <= interval <= 300, "watch interval must be 5-300 seconds")
    last_digest = None
    last_status = None
    while True:
        try:
            last_digest, status = poll_quota(policy_path, source_path, last_digest)
        except (OSError, ValueError, TypeError, AttributeError, KeyError):
            # Do not print raw exporter contents, credentials or file names.
            # Last valid observations age out under the controller's policy.
            status = "snapshot-unavailable-or-rejected"
        if status != last_status:
            print(json.dumps({"quota_import": status, "provider_queried": False}), flush=True)
            last_status = status
        if once:
            return 0 if status != "snapshot-unavailable-or-rejected" else 1
        time.sleep(interval)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--policy", type=Path, required=True, help="private controller dispatch-policy.json")
    sub = parser.add_subparsers(dest="action", required=True)
    routing = sub.add_parser("import-v1-routing")
    routing.add_argument("source", type=Path)
    routing.add_argument("--profile", action="append", required=True, help="V1 harness=registered V2 profile ID; repeat to add ordered alternate accounts")
    routing.add_argument("--replace", action="store_true")
    skill = sub.add_parser("import-skill")
    skill.add_argument("source", type=Path, help="UTF-8 SKILL.md; no linked files or scripts are loaded")
    skill.add_argument("--name", required=True)
    skill.add_argument("--project", action="append", required=True)
    skill.add_argument("--stage", action="append", required=True, choices=sorted(STAGES))
    skill.add_argument("--replace", action="store_true")
    pack = sub.add_parser("import-skill-pack", help="import reviewed portable instruction text atomically")
    pack.add_argument("source", type=Path)
    pack.add_argument("--project", action="append", required=True)
    pack.add_argument("--replace", action="store_true")
    quota = sub.add_parser("record-quota")
    quota.add_argument("source", type=Path, help="JSON object with observations array from a trusted quota exporter")
    watch = sub.add_parser("watch-quota", help="import private exporter snapshots periodically; no provider calls")
    watch.add_argument("source", type=Path)
    watch.add_argument("--interval-seconds", type=int, default=15)
    watch.add_argument("--once", action="store_true")
    args = parser.parse_args()
    try:
        if args.action == "import-v1-routing":
            profiles = {}
            for mapping in args.profile:
                harness, sep, profile = mapping.partition("=")
                require(sep and safe_id(harness) and safe_id(profile), "invalid harness mapping")
                accounts = profiles.setdefault(harness, [])
                require(profile not in accounts and len(accounts) < 17, "duplicate or oversized harness account pool")
                accounts.append(profile)
            converted = convert_v1(read_json(args.source), profiles)
            def update(existing):
                require(existing is None or args.replace, "policy already exists; use --replace deliberately")
                if existing is not None:
                    converted["skills"] = existing.get("skills", {})
                return converted
            update_private(args.policy, update)
            print("Imported routing lanes. Review unsupported V1 semantics in docs/dispatch-policy.md before using Auto.")
        elif args.action == "import-skill-pack":
            reviewed = read_json(args.source)
            def update(existing):
                require(existing is not None, "configure routing first")
                return add_skill_pack(existing, reviewed, args.project, args.replace)
            update_private(args.policy, update)
            print("Imported reviewed portable skill pack. No tools or permissions were granted.")
        elif args.action == "watch-quota":
            try:
                code = watch_quota(args.policy, args.source, args.interval_seconds, args.once)
            except KeyboardInterrupt:
                code = 0
            raise SystemExit(code)
        elif args.action == "record-quota":
            source = read_json(args.source)
            require(set(source) == {"observations"}, "expected observations object")
            def update(existing):
                require(existing is not None, "configure routing first")
                return record_quota(existing, source["observations"], int(time.time() * 1000))
            update_private(args.policy, update)
            print("Recorded actual supplied quota observations. No provider was queried.")
        else:
            body = read_regular(args.source, MAX_SKILL).decode("utf-8")
            def update(existing):
                require(existing is not None, "configure routing first")
                return add_skill(existing, args.name, body, args.project, args.stage, args.replace)
            update_private(args.policy, update)
            print("Imported approved task skill. No provider or task was started.")
    except (OSError, ValueError, TypeError, AttributeError) as exc:
        parser.exit(2, f"Import refused: {exc}\n")


if __name__ == "__main__":
    main()
