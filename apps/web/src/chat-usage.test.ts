import test from "node:test";
import assert from "node:assert/strict";
import { chatContext, readChatUsage } from "./chat-usage.ts";

const OWNER = { chatId: "pip-chat", quest: "Login tests", goblinName: "Builder", persona: "builder" };
const USAGE = { turn_id: "turn", used: 84_000, size: 200_000, reported_at_ms: 5 };

test("a chat's reported usage becomes its context, with nothing the agent did not report", () => {
  assert.deepEqual(chatContext(OWNER, USAGE), {
    chat_id: "pip-chat",
    quest: "Login tests",
    goblin_name: "Builder",
    persona: "builder",
    window_tokens: 200_000,
    used_tokens: 84_000,
    parts: [],
  });
});

test("a reported cost is kept with its currency code", () => {
  assert.deepEqual(chatContext(OWNER, { ...USAGE, cost: { amount: 0.42, currency: "usd" } })?.cost, { amount: 0.42, currency: "USD" });
});

test("a cost in something that is not a currency code is left out, and the context stays", () => {
  const context = chatContext(OWNER, { ...USAGE, cost: { amount: 12, currency: "CREDITS" } });
  assert.equal(context?.used_tokens, 84_000);
  assert.equal(context?.cost, undefined);
});

test("a compaction the host saw is kept with its time", () => {
  assert.equal(chatContext(OWNER, USAGE, { turn_id: "turn", compacted_at_ms: 1_700_000_000_000 })?.compacted_at_ms, 1_700_000_000_000);
});

for (const compaction of [undefined, null, { turn_id: "turn" }, { turn_id: "turn", compacted_at_ms: 0 }, { turn_id: "turn", compacted_at_ms: "soon" }]) {
  test(`${JSON.stringify(compaction)} is no compaction and leaves the context as it was`, () => {
    assert.deepEqual(chatContext(OWNER, USAGE, compaction), chatContext(OWNER, USAGE));
  });
}

const UNREADABLE: readonly { name: string; usage: unknown }[] = [
  { name: "no usage", usage: undefined },
  { name: "a null usage", usage: null },
  { name: "a window of zero", usage: { ...USAGE, size: 0 } },
  { name: "a negative use", usage: { ...USAGE, used: -1 } },
  { name: "figures that are not numbers", usage: { ...USAGE, used: "84000" } },
  { name: "a record with no turn", usage: { used: 1, size: 2, reported_at_ms: 5 } },
];

for (const { name, usage } of UNREADABLE) {
  test(`${name} is no context at all`, () => {
    assert.equal(readChatUsage(usage), null);
    assert.equal(chatContext(OWNER, usage), null);
  });
}

test("a context needs a quest and a goblin to be named for", () => {
  assert.equal(chatContext({ ...OWNER, quest: "" }, USAGE), null);
});
