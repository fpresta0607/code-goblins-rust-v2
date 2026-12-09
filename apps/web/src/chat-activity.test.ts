import test from "node:test";
import assert from "node:assert/strict";
import { currentStep } from "./chat-activity.ts";
import type { ChatTurn } from "./workspace-api";

const turn = (id: string, state: string): ChatTurn => ({ id, session_id: "session", state, text: "", created_at_ms: 1, updated_at_ms: 1 });
const activity = (parts: Record<string, unknown> = {}) => ({ turn_id: "t2", label: "Running cargo test login", reported_at_ms: 5, ...parts });

test("the step a goblin reported for its running turn is its current step", () => {
  assert.equal(currentStep({ turns: [turn("t1", "completed"), turn("t2", "running")], activity: activity() }), "Running cargo test login");
});

test("a goblin whose engine reports no step shows none", () => {
  assert.equal(currentStep({ turns: [turn("t2", "running")] }), null);
  assert.equal(currentStep({ turns: [turn("t2", "running")], activity: null }), null);
});

test("a step from a turn that has finished is not current", () => {
  assert.equal(currentStep({ turns: [turn("t2", "completed")], activity: activity() }), null);
  assert.equal(currentStep({ turns: [turn("t3", "running")], activity: activity() }), null);
});

const UNREADABLE: readonly (readonly [string, Record<string, unknown>])[] = [
  ["an empty step", { label: "" }],
  ["a step on two lines", { label: "Running\ncargo test" }],
  ["a step longer than 120 characters", { label: "x".repeat(121) }],
  ["a step with no turn", { turn_id: undefined }],
];

for (const [name, parts] of UNREADABLE) {
  test(`${name} is not shown`, () => {
    assert.equal(currentStep({ turns: [turn("t2", "running")], activity: activity(parts) }), null);
  });
}
