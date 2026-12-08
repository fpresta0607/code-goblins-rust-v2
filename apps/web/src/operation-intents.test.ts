import test from "node:test";
import assert from "node:assert/strict";
import { createOperationIntents } from "./operation-intents.ts";

function counter() {
  let next = 0;
  return () => `operation-${++next}`;
}

test("retrying the same payload in a scope reuses its operation ID", () => {
  const intents = createOperationIntents(counter());
  assert.equal(intents.operation("message:chat", { text: "Hi" }), "operation-1");
  assert.equal(intents.operation("message:chat", { text: "Hi" }), "operation-1");
});

test("a different payload or scope gets a new operation ID", () => {
  const intents = createOperationIntents(counter());
  intents.operation("message:chat", { text: "Hi" });
  assert.equal(intents.operation("message:chat", { text: "Hello" }), "operation-2");
  assert.equal(intents.operation("message:other", { text: "Hello" }), "operation-3");
});

test("a completed scope starts fresh, so the same text can be sent again", () => {
  const intents = createOperationIntents(counter());
  intents.operation("message:chat", { text: "Hi" });
  intents.complete("message:chat");
  assert.equal(intents.operation("message:chat", { text: "Hi" }), "operation-2");
});
