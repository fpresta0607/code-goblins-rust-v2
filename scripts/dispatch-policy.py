#!/usr/bin/env python3
"""Owner-side V1 routing and portable SKILL.md import for the V2 controller.

This writes only a private policy file; it does not execute skills, call a
provider, create an account or dispatch a task. Linux/macOS/WSL only.
"""
import argparse
import fcntl
import json
import os
from pathlib import Path
import re
import stat
import tempfile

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
        lanes[name] = {"profile_id": profiles[harness], "model": model}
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--policy", type=Path, required=True, help="private controller dispatch-policy.json")
    sub = parser.add_subparsers(dest="action", required=True)
    routing = sub.add_parser("import-v1-routing")
    routing.add_argument("source", type=Path)
    routing.add_argument("--profile", action="append", required=True, help="V1 harness=registered V2 profile ID")
    routing.add_argument("--replace", action="store_true")
    skill = sub.add_parser("import-skill")
    skill.add_argument("source", type=Path, help="UTF-8 SKILL.md; no linked files or scripts are loaded")
    skill.add_argument("--name", required=True)
    skill.add_argument("--project", action="append", required=True)
    skill.add_argument("--stage", action="append", required=True, choices=sorted(STAGES))
    skill.add_argument("--replace", action="store_true")
    args = parser.parse_args()
    try:
        if args.action == "import-v1-routing":
            profiles = {}
            for mapping in args.profile:
                harness, sep, profile = mapping.partition("=")
                require(sep and safe_id(harness) and safe_id(profile) and harness not in profiles, "invalid or duplicate harness mapping")
                profiles[harness] = profile
            converted = convert_v1(read_json(args.source), profiles)
            def update(existing):
                require(existing is None or args.replace, "policy already exists; use --replace deliberately")
                if existing is not None:
                    converted["skills"] = existing.get("skills", {})
                return converted
            update_private(args.policy, update)
            print("Imported routing lanes. Review unsupported V1 semantics in docs/dispatch-policy.md before using Auto.")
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
