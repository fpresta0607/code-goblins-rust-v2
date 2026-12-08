import assert from "node:assert/strict";
import test from "node:test";
import { sendKeyKind } from "./send-key-kind.ts";

const cases: [string, string, boolean, "send" | "stop"][] = [
  ["an idle composer sends", "", false, "send"],
  ["a running turn with nothing typed stops", "", true, "stop"],
  ["only spaces count as nothing typed", "  \n", true, "stop"],
  ["typed text is sent even while a turn runs", "also cover the expired case", true, "send"],
  ["typed text with no turn running sends", "hello", false, "send"],
];

for (const [name, draft, canStop, expected] of cases) {
  test(name, () => {
    assert.equal(sendKeyKind(draft, canStop), expected);
  });
}
