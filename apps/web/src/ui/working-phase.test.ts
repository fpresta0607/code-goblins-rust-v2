import test from "node:test";
import assert from "node:assert/strict";
import { workingLineText } from "./working-phase.ts";

test("workingLineText keeps the harness's own word while working", () => {
  assert.deepEqual(workingLineText({ kind: "working", word: "Forging" }), { word: "Forging" });
});

test("workingLineText names compacting and stopping", () => {
  assert.deepEqual(workingLineText({ kind: "compacting" }), { word: "Compacting" });
  assert.deepEqual(workingLineText({ kind: "stopping" }), { word: "Stopping" });
});

test("workingLineText gives a retry its attempt and reason", () => {
  assert.deepEqual(workingLineText({ kind: "retrying", attempt: 2, limit: 5, reason: "rate limited" }), {
    word: "Retrying",
    note: "attempt 2 of 5, rate limited",
  });
});
