import test from "node:test";
import assert from "node:assert/strict";
import { canSend, draftAfterSend, findActiveTakeover, findActiveTurn, ownerMessages, pendingMessages, projectOfChat, queueLine, sendNowTarget, steerOutcome, stopTarget, windowTurns } from "./chat-session.ts";
import type { Chat, ChatTakeover, ChatTurn, QueuedMessage, SteeringOperation } from "./workspace-api";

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

test("the owner's earlier messages are the turns in order, then the messages still queued", () => {
  const subject = chat({ turns: [turn("first", "completed"), turn("second", "running")], message_queue: [queued("third", "pending"), queued("gone", "cancelled")] });
  assert.deepEqual(ownerMessages(subject), ["first", "second", "third"]);
});

test("blank messages and a message repeated back to back are recalled once", () => {
  const texts = ["Run it", "Run it", "  ", "Ship it", "Run it"];
  const subject = chat({ turns: texts.map((text, index) => ({ ...turn(`t${index}`, "completed"), text })) });
  assert.deepEqual(ownerMessages(subject), ["Run it", "Ship it", "Run it"]);
  assert.deepEqual(ownerMessages(undefined), []);
});

const steering = (available: boolean, turnId = "now", operations: SteeringOperation[] = []): Chat["live_steering"] => ({ turn_id: turnId, available, operations });

const SEND_NOW_CASES: readonly { name: string; chat: Chat | undefined; expected: string | null }[] = [
  { name: "a running turn the engine offers live steering for", chat: chat({ kind: "pi", turns: [turn("now", "running")], live_steering: steering(true) }), expected: "now" },
  { name: "nothing when the engine reports no live steering", chat: chat({ turns: [turn("now", "running")] }), expected: null },
  { name: "nothing while the engine is not accepting steering", chat: chat({ kind: "pi", turns: [turn("now", "running")], live_steering: steering(false) }), expected: null },
  { name: "nothing when steering names another turn", chat: chat({ kind: "pi", turns: [turn("now", "running")], live_steering: steering(true, "before") }), expected: null },
  { name: "nothing for a queued turn that has not started", chat: chat({ kind: "pi", turns: [turn("now", "queued")], live_steering: steering(true) }), expected: null },
  { name: "nothing without a chat", chat: undefined, expected: null },
];

for (const { name, chat: subject, expected } of SEND_NOW_CASES) {
  test(`send now targets ${name}`, () => {
    assert.equal(sendNowTarget(subject), expected);
  });
}

const QUEUE_LINE_CASES: readonly (readonly [string, Chat, string | null])[] = [
  ["nothing waiting and nothing running", chat(), null],
  ["one message waiting while nothing runs", chat({ message_queue: [queued("a", "pending"), queued("b", "dispatched")] }), "1 message queued"],
  ["a running turn of an agent that takes no message during it", chat({ turns: [turn("now", "running")] }), "A message waits for this turn to end: this agent takes no message during a turn"],
  ["messages waiting on that turn", chat({ turns: [turn("now", "running")], message_queue: [queued("a", "pending"), queued("b", "pending")] }), "2 messages queued: this agent takes no message during a turn"],
  ["a running turn that takes a message now", chat({ kind: "pi", turns: [turn("now", "running")], live_steering: steering(true, "now") }), null],
  ["a turn that takes messages but not right now", chat({ kind: "pi", turns: [turn("now", "running")], live_steering: steering(false, "now") }), "A message waits for this turn to end: the agent is not taking a message right now"],
  ["a message waiting behind an uncertain turn", chat({ turns: [turn("now", "uncertain")], message_queue: [queued("a", "pending")] }), "1 message queued"],
];

for (const [name, subject, expected] of QUEUE_LINE_CASES) {
  test(`the queue line for ${name}`, () => {
    assert.equal(queueLine(subject), expected);
  });
}

const sentNow = (...states: SteeringOperation["state"][]) =>
  chat({ kind: "pi", turns: [turn("now", "running")], live_steering: steering(false, "now", states.map((state, index) => ({ id: `steer-${index}`, turn_id: "now", state }))) });

const OUTCOME_CASES: readonly (readonly [string, Chat, SteeringOperation["state"] | null])[] = [
  ["one message taken", sentNow("accepted"), "accepted"],
  ["one waiting beside one taken", sentNow("accepted", "pending"), "pending"],
  ["an unconfirmed one above all others", sentNow("rejected", "uncertain", "pending", "not_sent"), "uncertain"],
  ["a refused one above one the turn ended before", sentNow("not_sent", "rejected"), "rejected"],
  ["one the turn ended before above one waiting", sentNow("pending", "not_sent"), "not_sent"],
  ["nothing sent now in this turn", sentNow(), null],
  ["a chat without live steering", chat(), null],
];

for (const [name, subject, expected] of OUTCOME_CASES) {
  test(`what was sent now shows ${name}`, () => {
    assert.equal(steerOutcome(subject), expected);
  });
}

const AFTER_SEND_CASES: readonly (readonly [string, string, string, string])[] = [
  ["the sent text leaves the composer", "Ship it", "Ship it", ""],
  ["spaces around the sent text do not keep it", "  Ship it\n", "Ship it", ""],
  ["text typed while the send was in flight stays", "Ship it, then tell me", "Ship it", "Ship it, then tell me"],
  ["a draft cleared meanwhile stays cleared", "", "Ship it", ""],
];

for (const [name, current, sent, expected] of AFTER_SEND_CASES) {
  test(`after a send, ${name}`, () => {
    assert.equal(draftAfterSend(current, sent), expected);
  });
}

test("a conversation's files are the files of the project it works in", () => {
  const projects = [
    { id: "atlas", name: "Atlas", cwd: "/projects/atlas", created_at_ms: 0 },
    { id: "task-1", name: "Login fix", cwd: "/worktrees/task-1", created_at_ms: 0 },
  ];
  assert.equal(projectOfChat(chat({ cwd: "/worktrees/task-1" }), projects), "task-1");
  assert.equal(projectOfChat(chat({ cwd: "/projects/atlas" }), projects), "atlas");
  assert.equal(projectOfChat(chat({ cwd: "/elsewhere" }), projects), null);
  assert.equal(projectOfChat(undefined, projects), null);
});

test("the stream shows the newest turns and counts the earlier ones", () => {
  const turns = ["a", "b", "c", "d", "e"].map((id) => turn(id, "completed"));
  const windowed = windowTurns(turns, 2);
  assert.deepEqual(windowed.visible.map((item) => item.id), ["d", "e"]);
  assert.equal(windowed.earlierCount, 3);
  assert.deepEqual(windowTurns(turns, 30), { visible: turns, earlierCount: 0 });
  assert.deepEqual(windowTurns([], 30), { visible: [], earlierCount: 0 });
});
