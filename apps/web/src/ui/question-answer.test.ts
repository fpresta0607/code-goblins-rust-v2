import test from "node:test";
import assert from "node:assert/strict";
import { canSendAnswer, OTHER_OPTION_ID } from "./question-answer.ts";

test("canSendAnswer needs a chosen option", () => {
  assert.equal(canSendAnswer(null, ""), false);
  assert.equal(canSendAnswer("fix", ""), true);
});

test("canSendAnswer needs text for the Other option", () => {
  assert.equal(canSendAnswer(OTHER_OPTION_ID, ""), false);
  assert.equal(canSendAnswer(OTHER_OPTION_ID, "   "), false);
  assert.equal(canSendAnswer(OTHER_OPTION_ID, "Ship Friday"), true);
});

test("canSendAnswer ignores stray Other text when another option is chosen", () => {
  assert.equal(canSendAnswer("fix", "left over"), true);
});
