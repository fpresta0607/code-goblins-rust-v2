import test from "node:test";
import assert from "node:assert/strict";
import { createOperationPress } from "./operation-press.ts";

function counter() {
  let count = 0;
  return () => `operation-${++count}`;
}

function deferred() {
  let settle: { resolve: () => void; reject: (error: Error) => void } = { resolve: () => undefined, reject: () => undefined };
  const promise = new Promise<void>((resolve, reject) => {
    settle = { resolve, reject };
  });
  return { promise, ...settle };
}

test("a second press while the first is with the engine sends nothing", async () => {
  const presses = createOperationPress<"updates">(counter());
  const sent: string[] = [];
  const first = deferred();
  const firstPress = presses.press({ key: "update:codex", scope: "updates" }, (operationId) => {
    sent.push(operationId);
    return first.promise;
  });
  assert.equal(await presses.press({ key: "update:codex", scope: "updates" }, async (operationId) => void sent.push(operationId)), false);
  assert.equal(await presses.press({ key: "update:pi", scope: "updates" }, async (operationId) => void sent.push(operationId)), false);
  first.resolve();
  assert.equal(await firstPress, true);
  assert.deepEqual(sent, ["operation-1"]);
});

test("the press is busy while it is with the engine, and only then", async () => {
  const presses = createOperationPress<"agents">(counter());
  const send = deferred();
  const intent = { key: "install:opencode", scope: "agents" } as const;
  const pressed = presses.press(intent, () => send.promise);
  assert.deepEqual(presses.read().busy, intent);
  send.resolve();
  await pressed;
  assert.equal(presses.read().busy, null);
});

test("a retry after a failure is the same operation, and a press after a success is a new one", async () => {
  const presses = createOperationPress<"agents">(counter());
  const sent: string[] = [];
  const intent = { key: "sign-in:codex", scope: "agents" } as const;
  await presses.press(intent, async (operationId) => {
    sent.push(operationId);
    throw new Error("the engine did not answer");
  });
  await presses.press(intent, async (operationId) => void sent.push(operationId));
  await presses.press(intent, async (operationId) => void sent.push(operationId));
  assert.deepEqual(sent, ["operation-1", "operation-1", "operation-2"]);
});

test("a failure names where it happened and is cleared when the next press starts", async () => {
  const presses = createOperationPress<"agents" | "updates">(counter());
  assert.equal(await presses.press({ key: "install:opencode", scope: "agents" }, () => Promise.reject(new Error("the download stopped"))), false);
  assert.deepEqual(presses.read().failure, { scope: "agents", message: "the download stopped" });
  const next = deferred();
  const pressed = presses.press({ key: "update:codex", scope: "updates" }, () => next.promise);
  assert.equal(presses.read().failure, null);
  next.resolve();
  await pressed;
});

test("every change is told to whoever listens, until they stop", async () => {
  const presses = createOperationPress<"updates">(counter());
  let heard = 0;
  const stop = presses.subscribe(() => heard++);
  await presses.press({ key: "update:codex", scope: "updates" }, async () => undefined);
  assert.equal(heard, 2);
  stop();
  await presses.press({ key: "update:codex", scope: "updates" }, async () => undefined);
  assert.equal(heard, 2);
});
