import test from "node:test";
import assert from "node:assert/strict";
import type { RunCard } from "../owner-cards-api.ts";
import { amountOfOutput, amountOfTime, limitText, runStatus, terminalToClose } from "./run-model.ts";

const CARD: RunCard = {
  kind: "run",
  id: "run-sign-in",
  digest: "c".repeat(64),
  project_id: "atlas",
  folder: "/projects/atlas",
  program: "/usr/bin/true",
  argv: ["gh", "auth", "login"],
  needs_typing: true,
  why: "Open a pull request",
  changes: "Signs GitHub in",
  notice: "Files this command reads are not checked",
  asked_by: { role: "goblin", chat_id: "pip" },
  state: "running",
  session_id: "run-session",
  lines: [],
  created_at_ms: 1,
  updated_at_ms: 1,
};

const STATUS_CASES: readonly (readonly [string, Partial<RunCard>, string | null])[] = [
  ["waits", { state: "waiting" }, null],
  ["runs in a terminal", {}, "Running in a terminal"],
  ["runs quietly", { needs_typing: false, limits: { seconds: 600, output_bytes: 1048576 } }, "Running"],
  ["ended cleanly", { state: "ended", end: { how: "exited", code: 0 } }, "Ended cleanly"],
  ["failed", { state: "ended", end: { how: "exited", code: 2 } }, "Failed with exit 2"],
  ["hit its time limit", { state: "ended", end: { how: "time_limit", seconds: 600 } }, "Stopped at 10 min"],
  ["hit its output bound", { state: "ended", end: { how: "output_limit", bytes: 1048576 } }, "Stopped at 1 MB of output"],
  ["did not start", { state: "ended", end: { how: "not_started", reason: "gh is not on PATH" } }, "Did not start: gh is not on PATH"],
  ["is uncertain", { state: "uncertain", end: { how: "uncertain", reason: "the engine stopped" } }, "Outcome unknown: the engine stopped"],
  ["was declined", { state: "declined" }, "Declined"],
];

for (const [name, parts, expected] of STATUS_CASES) {
  test(`a command that ${name} says ${JSON.stringify(expected)}`, () => {
    assert.equal(runStatus({ ...CARD, ...parts })?.text ?? null, expected);
  });
}

test("the stated limits read as time and output", () => {
  assert.equal(limitText({ ...CARD, needs_typing: false, limits: { seconds: 90, output_bytes: 65536 } }), "Stops at 90 s or 64 KB of output");
  assert.equal(limitText(CARD), null);
  assert.equal(amountOfTime(7200), "2 h");
  assert.equal(amountOfOutput(10), "10 bytes");
});

test("the terminal closes by itself only when its command ends cleanly", () => {
  const clean = { ...CARD, state: "ended", end: { how: "exited", code: 0 } } as const;
  const failed = { ...CARD, state: "ended", end: { how: "exited", code: 1 } } as const;
  assert.deepEqual(terminalToClose([CARD], [clean]), ["run-session"]);
  assert.deepEqual(terminalToClose([clean], [clean]), []);
  assert.deepEqual(terminalToClose([CARD], [failed]), []);
  assert.deepEqual(terminalToClose([CARD], [CARD]), []);
});
