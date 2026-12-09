import test from "node:test";
import assert from "node:assert/strict";
import { checksLabel, resultsTally, type CheckResult } from "./check-result.ts";

const ready = (results: readonly CheckResult[]) => ({ status: "ready", data: results.map((result) => ({ result })) }) as const;

const LABEL_CASES: readonly { name: string; checks: Parameters<typeof checksLabel>[0]; expected: string }[] = [
  { name: "a stage with no checks", checks: ready([]), expected: "No checks" },
  { name: "one passed check", checks: ready(["passed"]), expected: "1 check: 1 passed" },
  { name: "checks of every result", checks: ready(["not_run", "passed", "failed", "passed"]), expected: "4 checks: 2 passed, 1 failed, 1 not run" },
  { name: "checks the engine does not report", checks: { status: "unavailable" }, expected: "Checks not reported" },
  { name: "checks on their way", checks: { status: "loading" }, expected: "Checks loading" },
  { name: "checks that could not be read", checks: { status: "error", message: "The controller did not answer" }, expected: "Checks not read" },
];

const TALLY_CASES: readonly { results: readonly CheckResult[]; expected: string }[] = [
  { results: [], expected: "No checks" },
  { results: ["passed", "passed"], expected: "2 passed" },
  { results: ["not_run", "failed", "passed"], expected: "1 passed, 1 failed, 1 not run" },
];

for (const { results, expected } of TALLY_CASES) {
  test(`resultsTally counts ${JSON.stringify(results)} as ${expected}`, () => {
    assert.equal(resultsTally(results.map((result) => ({ result }))), expected);
  });
}

for (const { name, checks, expected } of LABEL_CASES) {
  test(`checksLabel names ${name}`, () => {
    assert.equal(checksLabel(checks), expected);
  });
}
