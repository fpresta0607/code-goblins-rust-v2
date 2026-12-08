#!/usr/bin/env python3
"""Read-only release preflight. Never signs, installs or publishes anything.

The checklist is necessary, not sufficient. CI and physical qualification,
independent review, final signing and owner publication remain distinct.
"""
import argparse
import json
import re
import sys
from pathlib import Path

EXPECTED = frozenset(["A01","A02","A03","A04","A05","A06","A07","A08","B01","B02","B03","B04","B05","B06","B07","B08","B09","B10","C01","C02","C03","C04","C05","C06","C07","C08","C09","C10","D01","D02","D03","D04","D05","D06","D07","D08","D09","E01","E02","E03","E04","E05","E06","E07","E08","E09","E10","E11","F01","F02","F03","F04","F05","F06","F07","F08","F09","F10","G01","G02","G03","G04","G05","G06","G07","G08","G09","H01","H02","H03","H04","H05","H06","H07","H08","H09","H10","H11","H12"])
CHECKBOX = re.compile(r"^- \[([ xX])\] ([A-H][0-9]{2})(?:\s|$)", re.MULTILINE)
EVIDENCE = re.compile(r"^- Evidence ([A-H][0-9]{2}) \| (.+)$", re.MULTILINE)


def inspect(plan):
    entries = CHECKBOX.findall(plan)
    actual = {identifier for _, identifier in entries}
    missing = sorted(EXPECTED - actual)
    unexpected = sorted(actual - EXPECTED)
    duplicates = sorted({identifier for _, identifier in entries
                         if sum(item[1] == identifier for item in entries) > 1})
    open_gates = sorted(identifier for state, identifier in entries if state == " ")
    checked_gates = {identifier for state, identifier in entries
                     if state.lower() == "x" and identifier in EXPECTED}
    evidenced_gates = set()
    for identifier, row in EVIDENCE.findall(plan):
        fields = [field.strip() for field in row.split("|")]
        if len(fields) != 7:
            continue
        result, commit, *details, link = fields
        if (result == "PASS" and all(details) and re.fullmatch(r"[0-9a-f]{40}", commit)
                and re.fullmatch(r"<https://[a-zA-Z0-9.-]+/[^\s<>]+>", link)):
            evidenced_gates.add(identifier)
    missing_evidence = sorted(checked_gates - evidenced_gates)
    return {
        "expected": len(EXPECTED),
        "checked": len(checked_gates),
        "open": open_gates,
        "missing_evidence": missing_evidence,
        "missing": missing,
        "unexpected": unexpected,
        "duplicates": duplicates,
        "checklist_complete": not (missing or unexpected or duplicates or open_gates or missing_evidence),
        "signing_or_publication_authorized": False,
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plan", type=Path, default=Path("docs/production-acceptance.md"))
    parser.add_argument("--require-complete", action="store_true",
                        help="Fail if any production gate is open or lacks a passing evidence record")
    args = parser.parse_args(argv)
    try:
        report = inspect(args.plan.read_text(encoding="utf-8"))
    except (OSError, UnicodeError) as error:
        print(f"Cannot read acceptance plan: {error}", file=sys.stderr)
        return 2
    print(json.dumps(report, indent=2))
    if report["missing"] or report["unexpected"] or report["duplicates"]:
        return 2
    return int(args.require_complete and not report["checklist_complete"])


if __name__ == "__main__":
    sys.exit(main())
