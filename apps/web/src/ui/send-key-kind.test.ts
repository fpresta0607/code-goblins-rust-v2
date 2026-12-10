import assert from "node:assert/strict";
import test from "node:test";
import { SEND_KEY_LABELS, SENT_NOW_LINES, sendKeyKind, type SendKeyKind } from "./send-key-kind.ts";

const cases: [string, string, boolean, boolean, SendKeyKind][] = [
  ["an idle composer sends", "", false, false, "send"],
  ["a running turn with nothing typed stops", "", true, false, "stop"],
  ["only spaces count as nothing typed", "  \n", true, true, "stop"],
  ["typed text is sent even while a turn runs", "also cover the expired case", true, false, "send"],
  ["typed text with no turn running sends", "hello", false, false, "send"],
  ["typed text goes into the running turn when the engine offers it", "also cover the expired case", true, true, "now"],
  ["a mark the owner never typed is sent as a message", "!ls", false, false, "send"],
];

const commands: [string, string, boolean, boolean][] = [
  ["a command is run, never sent into the turn", "!cargo test", true, true],
  ["a command with no turn running is run", "!ls", false, false],
  ["the mark alone already shows the run key", "!", true, false],
];

for (const [name, draft, canStop, canSendNow, expected] of cases) {
  test(name, () => {
    assert.equal(sendKeyKind(draft, canStop, canSendNow), expected);
  });
}

for (const [name, draft, canStop, canSendNow] of commands) {
  test(name, () => {
    assert.equal(sendKeyKind(draft, canStop, canSendNow, true), "run");
  });
}

test("each kind of key is named in two words or fewer", () => {
  for (const label of Object.values(SEND_KEY_LABELS)) assert.ok(label.split(" ").length <= 2, label);
});

const SENT_NOW_TONES = [
  ["pending", "muted"],
  ["accepted", "muted"],
  ["rejected", "danger"],
  ["not_sent", "danger"],
  ["uncertain", "danger"],
] as const;

for (const [state, tone] of SENT_NOW_TONES) {
  test(`a message sent now that is ${state} says so on one ${tone} line`, () => {
    assert.equal(SENT_NOW_LINES[state].tone, tone);
    assert.ok(SENT_NOW_LINES[state].text.length > 0);
    assert.ok(!SENT_NOW_LINES[state].text.includes("\n"));
  });
}
