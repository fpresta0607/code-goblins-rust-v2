import test from "node:test";
import assert from "node:assert/strict";
import { canSend, findActiveTakeover, findActiveTurn, pendingMessages, stopTarget, windowTurns } from "./chat-session.ts";
import type { Chat, ChatTakeover, ChatTurn, QueuedMessage } from "./workspace-api";

const turn = (id: string, state: string): ChatTurn => ({ id, session_id: "session", state, text: id, created_at_ms: 0, updated_at_ms: 0 });
const takeover = (operation_id: string, state: string): ChatTakeover => ({ operation_id, session_id: "terminal", provider_session_id: "provider", state, created_at_ms: 0, updated_at_ms: 0 });
const queued = (id: string, state: QueuedMessage["state"]): QueuedMessage => ({ id, text: id, state, revision: 1, priority: 0, created_at_ms: 0, updated_at_ms: 0 });
const chat = (parts: Partial<Chat> = {}): Chat => ({ id: "chat", kind: "codex", cwd: "/project", created_at_ms: 0, updated_at_ms: 0, turns: [], ...parts });

for (const state of ["queued", "running", "cancelling", "uncertain"]) {
  test(`a ${state} turn is the active turn`, () => {
    assert.equal(findActiveTurn(chat({ turns: [turn("old", "completed"), turn("now", state)] }))?.id, "now");
  });
}

test("a chat with only settled turns, or no chat, has no active turn", () => {
  assert.equal(findActiveTurn(chat({ turns: [turn("a", "completed"), turn("b", "failed"), turn("c", "cancelled")] })), undefined);
  assert.equal(findActiveTurn(undefined), undefined);
  assert.equal(findActiveTakeover(chat()), undefined);
});

test("only pending messages are still queued", () => {
  const messages = [queued("a", "pending"), queued("b", "dispatched"), queued("c", "cancelled")];
  assert.deepEqual(pendingMessages(chat({ message_queue: messages })).map((message) => message.id), ["a"]);
  assert.deepEqual(pendingMessages(chat()), []);
});

const STOP_CASES: readonly { name: string; chat: Chat; expected: ReturnType<typeof stopTarget> }[] = [
  { name: "a running turn", chat: chat({ turns: [turn("now", "running")] }), expected: { kind: "turn", turnId: "now" } },
  { name: "a queued turn", chat: chat({ turns: [turn("now", "queued")] }), expected: { kind: "turn", turnId: "now" } },
  { name: "a running terminal handoff", chat: chat({ takeovers: [takeover("handoff", "running")] }), expected: { kind: "takeover", operationId: "handoff" } },
  { name: "nothing when the turn is uncertain", chat: chat({ turns: [turn("now", "uncertain")] }), expected: null },
  { name: "nothing when the handoff is uncertain", chat: chat({ takeovers: [takeover("handoff", "uncertain")] }), expected: null },
  { name: "nothing when idle", chat: chat({ turns: [turn("done", "completed")] }), expected: null },
];

for (const { name, chat: subject, expected } of STOP_CASES) {
  test(`stop cancels ${name}`, () => {
    assert.deepEqual(stopTarget(subject), expected);
  });
}

const SEND_CASES: readonly { name: string; chat: Chat | undefined; draft: string; isConnected: boolean; isBusy: boolean; expected: boolean }[] = [
  { name: "a typed draft on a connected chat", chat: chat(), draft: "Go", isConnected: true, isBusy: false, expected: true },
  { name: "a draft while a turn runs, which queues", chat: chat({ turns: [turn("now", "running")] }), draft: "Go", isConnected: true, isBusy: false, expected: true },
  { name: "an empty draft", chat: chat(), draft: "  \n", isConnected: true, isBusy: false, expected: false },
  { name: "a missing chat", chat: undefined, draft: "Go", isConnected: true, isBusy: false, expected: false },
  { name: "a disconnected controller", chat: chat(), draft: "Go", isConnected: false, isBusy: false, expected: false },
  { name: "a send already in flight", chat: chat(), draft: "Go", isConnected: true, isBusy: true, expected: false },
];

for (const { name, chat: subject, draft, isConnected, isBusy, expected } of SEND_CASES) {
  test(`send is ${expected ? "allowed" : "refused"} for ${name}`, () => {
    assert.equal(canSend(subject, draft, isConnected, isBusy), expected);
  });
}

test("the stream shows the newest turns and counts the earlier ones", () => {
  const turns = ["a", "b", "c", "d", "e"].map((id) => turn(id, "completed"));
  const windowed = windowTurns(turns, 2);
  assert.deepEqual(windowed.visible.map((item) => item.id), ["d", "e"]);
  assert.equal(windowed.earlierCount, 3);
  assert.deepEqual(windowTurns(turns, 30), { visible: turns, earlierCount: 0 });
  assert.deepEqual(windowTurns([], 30), { visible: [], earlierCount: 0 });
});
