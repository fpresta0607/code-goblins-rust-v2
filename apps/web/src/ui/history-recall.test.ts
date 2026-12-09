import assert from "node:assert/strict";
import test from "node:test";
import { recall, type RecallStep, type RecallWalk } from "./history-recall.ts";

const HISTORY = ["Fix the login tests", "Run the suite\nand report", "Ship it"];
const at = (text: string, position = text.length) => ({ start: position, end: position });

function walkFrom(steps: readonly ("older" | "newer")[], draft = ""): RecallStep {
  let shown = draft;
  let walk: RecallWalk | null = null;
  for (const direction of steps) {
    const step = recall(HISTORY, walk, shown, at(shown, direction === "older" ? 0 : shown.length), direction);
    assert.ok(step, `${direction} moves the walk`);
    shown = step.draft;
    walk = step.walk;
  }
  return { draft: shown, walk };
}

test("Up in an empty composer shows the newest message", () => {
  assert.equal(walkFrom(["older"]).draft, "Ship it");
});

test("Up again walks to older messages and stops at the oldest", () => {
  assert.equal(walkFrom(["older", "older"]).draft, "Run the suite\nand report");
  assert.equal(walkFrom(["older", "older", "older"]).draft, "Fix the login tests");
  const oldest = walkFrom(["older", "older", "older"]);
  assert.equal(recall(HISTORY, oldest.walk, oldest.draft, at(oldest.draft, 0), "older"), null);
});

test("Down walks back toward the newest", () => {
  assert.equal(walkFrom(["older", "older", "older", "newer"]).draft, "Run the suite\nand report");
});

test("Down past the newest restores the unsent draft and ends the walk", () => {
  const back = walkFrom(["older", "older", "newer", "newer"], "half typed");
  assert.deepEqual(back, { draft: "half typed", walk: null });
});

test("Down with no walk leaves the caret to the field", () => {
  assert.equal(recall(HISTORY, null, "", at(""), "newer"), null);
  assert.equal(recall(HISTORY, null, "half typed", at("half typed"), "newer"), null);
});

const CARET_CASES: readonly (readonly [string, string, number, "older" | "newer", boolean])[] = [
  ["Up with the caret on the first line of a typed draft recalls", "one\ntwo", 2, "older", true],
  ["Up with the caret below the first line moves the caret instead", "one\ntwo", 5, "older", false],
  ["Up with text selected moves the caret instead", "one", -1, "older", false],
];

for (const [name, draft, position, direction, isRecalled] of CARET_CASES) {
  test(name, () => {
    const caret = position < 0 ? { start: 0, end: draft.length } : at(draft, position);
    assert.equal(recall(HISTORY, null, draft, caret, direction) !== null, isRecalled);
  });
}

test("Down on a recalled message that spans lines waits for the caret to reach the last line", () => {
  const walked = walkFrom(["older", "older"]);
  assert.equal(recall(HISTORY, walked.walk, walked.draft, at(walked.draft, 3), "newer"), null);
  assert.equal(recall(HISTORY, walked.walk, walked.draft, at(walked.draft), "newer")?.draft, "Ship it");
});

test("editing a recalled message ends the walk, so Up starts again from the newest", () => {
  const walked = walkFrom(["older", "older"]);
  const edited = `${walked.draft}!`;
  const step = recall(HISTORY, walked.walk, edited, at(edited, 0), "older");
  assert.equal(step?.draft, "Ship it");
  assert.equal(step?.walk?.unsent, edited);
});

test("a conversation with no earlier messages recalls nothing", () => {
  assert.equal(recall([], null, "", at(""), "older"), null);
});
