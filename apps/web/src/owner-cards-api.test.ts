import test from "node:test";
import assert from "node:assert/strict";
import { readCards, type BudgetCard, type ElicitationCard, type KeyCard, type SignInCard, type SpendCard } from "./owner-cards-api.ts";

const character = (code: number) => String.fromCharCode(code);
const isUnreadable = (card: unknown) => assert.deepEqual(readCards({ cards: [card] }).cards.map((read) => read.kind), ["unreadable"]);

const SIGN_IN: SignInCard = {
  kind: "sign_in",
  id: "sign-in-codex-default",
  agent_id: "codex",
  agent_name: "Codex",
  account: "default",
  cause: "expired",
  version: "0.147.0",
  reason: "The agent is not signed in: Run the login first",
  created_at_ms: 5,
};

test("a sign-in card is read as the engine lists it", () => {
  assert.deepEqual(readCards({ cards: [SIGN_IN] }).cards, [SIGN_IN]);
  assert.deepEqual(readCards({ cards: [{ ...SIGN_IN, session_id: "agent-sign-in-codex" }] }).cards, [{ ...SIGN_IN, session_id: "agent-sign-in-codex" }]);
});

const SIGN_IN_REFUSED: readonly (readonly [string, unknown])[] = [
  ["an unknown field", { ...SIGN_IN, link: "https://example.test" }],
  ["a right-to-left override in the agent's name", { ...SIGN_IN, agent_name: `Codex${character(0x202e)}` }],
  ["a line break in the reason", { ...SIGN_IN, reason: `expired${character(10)}again` }],
  ["marks stacked over a letter of the reason", { ...SIGN_IN, reason: `expired${character(0x301).repeat(4)}` }],
  ["a version with a space", { ...SIGN_IN, version: "1.0 beta" }],
  ["no account", { ...SIGN_IN, account: undefined }],
  ["an unknown cause", { ...SIGN_IN, cause: "revoked" }],
];

for (const [name, card] of SIGN_IN_REFUSED) {
  test(`a sign-in card with ${name} is not read`, () => {
    isUnreadable(card);
  });
}

const CODE: ElicitationCard = {
  kind: "elicitation",
  id: "ask-1",
  agent_id: "gemini",
  agent_name: "Gemini CLI",
  account: "default",
  message: "Enter the code from your browser",
  ask: { kind: "field", title: "Sign-in code", receives: "Gemini CLI receives what you type" },
  created_at_ms: 7,
};

test("an agent's address as long as the engine takes is read", () => {
  const url = `https://login.example.com/${"a".repeat(4000)}`;
  const address: ElicitationCard = { ...CODE, ask: { kind: "address", url, host: "login.example.com" } };

  assert.deepEqual(readCards({ cards: [address] }).cards, [address]);
});

test("an agent's request for a field or an address is read as the engine lists it", () => {
  const address: ElicitationCard = { ...CODE, id: "ask-2", ask: { kind: "address", url: "https://login.example.com/device", host: "login.example.com" } };

  assert.deepEqual(readCards({ cards: [CODE, address] }).cards, [CODE, address]);
});

const ASK_REFUSED: readonly (readonly [string, unknown])[] = [
  ["a typed value", { ...CODE, value: "typed" }],
  ["an address that is not https", { ...CODE, ask: { kind: "address", url: "http://login.example.com/device", host: "login.example.com" } }],
  ["a script address", { ...CODE, ask: { kind: "address", url: "javascript:alert(1)", host: "login.example.com" } }],
  ["a host that is not the address's own", { ...CODE, ask: { kind: "address", url: "https://elsewhere.example.com/device", host: "login.example.com" } }],
  ["an unknown kind of question", { ...CODE, ask: { kind: "choice", label: "Pick" } }],
  ["a right-to-left override in the message", { ...CODE, message: `Enter${character(0x202e)}` }],
  ["marks stacked over a letter of the message", { ...CODE, message: `Enter${character(0x301).repeat(40)}` }],
  ["marks stacked over a letter of the field's title", { ...CODE, ask: { kind: "field", title: `Code${character(0x336).repeat(4)}`, receives: "Gemini CLI receives what you type" } }],
  ["a field that does not say who receives it", { ...CODE, ask: { kind: "field", title: "Sign-in code" } }],
  ["a field the agent labels itself", { ...CODE, ask: { kind: "field", label: "OpenRouter key for project Atlas", receives: "Gemini CLI receives what you type" } }],
  ["an address shown to a phone", { ...CODE, ask: { kind: "host_only", host: "login.example.com" } }],
];

for (const [name, card] of ASK_REFUSED) {
  test(`an agent's request with ${name} is not read`, () => {
    isUnreadable(card);
  });
}

const KEY: KeyCard = {
  kind: "key",
  id: "key-hero",
  project_id: "atlas",
  asked_by: { role: "goblin", chat_id: "pip", task_id: "hero" },
  need: { kind: "provider_key", provider: "openrouter", provider_name: "OpenRouter" },
  receives: "Every agent signed in with OpenRouter receives it, in every project",
  why: "Make the hero image",
  created_at_ms: 9,
};

const BUDGET: BudgetCard = {
  kind: "budget_spent",
  id: "budget-0123456789abcdef0123456789abcdef",
  task_id: "fix-parser",
  project_id: "atlas",
  title: "Fix the parser",
  tier: "standard",
  repairs: 2,
  why: "Its standard checking allows 2 automatic repairs and all of them are used, yet the last check still failed. Nothing more changes until you look at it.",
  created_at_ms: 7,
};

test("a card for a quest whose repairs are used up is read with and without its tier", () => {
  const { tier: _tier, ...untiered } = BUDGET;

  assert.deepEqual(readCards({ cards: [BUDGET, { ...untiered, id: "budget-other" }] }).cards, [BUDGET, { ...untiered, id: "budget-other" }]);
});

const BUDGET_REFUSED: readonly (readonly [string, unknown])[] = [
  ["an unknown field", { ...BUDGET, resume: true }],
  ["an unknown tier", { ...BUDGET, tier: "extreme" }],
  ["a right-to-left override in the title", { ...BUDGET, title: `Fix${character(0x202e)} it` }],
  ["a line break in why", { ...BUDGET, why: `Used${character(10)}up` }],
  ["a long why", { ...BUDGET, why: "x".repeat(241) }],
  ["a negative count of repairs", { ...BUDGET, repairs: -1 }],
  ["no quest", { ...BUDGET, task_id: undefined }],
];

for (const [name, card] of BUDGET_REFUSED) {
  test(`a card for used up repairs with ${name} is not read`, () => {
    isUnreadable(card);
  });
}

test("a key card is read for a provider key and for a project secret", () => {
  const secret: KeyCard = { ...KEY, id: "key-payments", need: { kind: "project_secret", variable: "PAYMENTS_SECRET", agent_ids: ["claude-code"] } };
  const shared: KeyCard = { ...KEY, id: "key-shared", need: { kind: "project_secret", variable: "PAYMENTS_SECRET", agent_ids: [] } };

  assert.deepEqual(readCards({ cards: [KEY, secret, shared] }).cards, [KEY, secret, shared]);
});

test("a reason keeps the accents a letter takes", () => {
  const accented: KeyCard = { ...KEY, why: `Vie${character(0x302)}${character(0x323)}t` };

  assert.deepEqual(readCards({ cards: [accented] }).cards, [accented]);
});

const KEY_REFUSED: readonly (readonly [string, unknown])[] = [
  ["no line saying who receives it", { ...KEY, receives: undefined }],
  ["a value", { ...KEY, value: "typed by the goblin" }],
  ["a value inside what it needs", { ...KEY, need: { ...KEY.need, value: "typed by the goblin" } }],
  ["a variable name with a space", { ...KEY, need: { kind: "project_secret", variable: "MY KEY" } }],
  ["a right-to-left override in why", { ...KEY, why: `Make${character(0x202e)} it` }],
  ["marks stacked over a letter of why", { ...KEY, why: `Make${character(0x301).repeat(4)} it` }],
  ["a long why", { ...KEY, why: "x".repeat(241) }],
  ["both a provider and a variable", { ...KEY, need: { kind: "provider_key", provider: "openrouter", provider_name: "OpenRouter", variable: "X" } }],
];

for (const [name, card] of KEY_REFUSED) {
  test(`a key card with ${name} is not read`, () => {
    isUnreadable(card);
  });
}

test("one card that cannot be read leaves the others readable and can still be declined", () => {
  const bad = { ...KEY, id: "key-bad", why: `Check${character(0x2065)} the build` };

  assert.deepEqual(readCards({ cards: [bad, KEY] }).cards, [{ kind: "unreadable", id: "key-bad", of: "key", can_decline: true, created_at_ms: 9 }, KEY]);
});

const UNREADABLE: readonly (readonly [string, unknown, Record<string, unknown>])[] = [
  ["a sign-in, which the engine alone closes", { kind: "sign_in", id: "sign-in-codex-default" }, { of: "sign_in", can_decline: false }],
  ["an agent's question", { kind: "elicitation", id: "ask-1" }, { of: "elicitation", can_decline: true }],
  ["a quest's used up repairs, which resolve when the quest does", { kind: "budget_spent", id: "budget-1" }, { of: "budget_spent", can_decline: false }],
  ["a card with no usable id", { kind: "key", id: "../x" }, { id: "unreadable-0", can_decline: false }],
  ["a card of a kind this screen does not know", { kind: "shell", id: "shell-1" }, { of: null, can_decline: false }],
  ["something that is not a card", 7, { id: "unreadable-0", of: null, can_decline: false }],
];

for (const [name, card, expected] of UNREADABLE) {
  test(`an unreadable ${name} says what can be done with it`, () => {
    const [read] = readCards({ cards: [card] }).cards;

    assert.deepEqual(Object.fromEntries(Object.keys(expected).map((key) => [key, (read as Record<string, unknown>)[key]])), expected);
  });
}

test("a reply with two cards of the same id or an unknown field is refused", () => {
  assert.throws(() => readCards({ cards: [KEY, KEY] }), /does not understand/);
  assert.throws(() => readCards({ cards: [], next: 1 }), /does not understand/);
});

const SPEND: SpendCard = {
  kind: "spend",
  id: "spend-4f2c",
  task_id: "shop-rate-limit",
  quest: "Add rate limiting to the shop API",
  chat_id: "pip-chat",
  agent_id: "pi-acp",
  agent_name: "Pi",
  provider: "openrouter",
  provider_name: "OpenRouter",
  model: "z-ai/glm-5.4",
  model_name: "GLM 5.4",
  input_price: 1.4,
  output_price: 4.4,
  price_list: { source: "OpenRouter's public model list", dated_ms: 5, currency: "USD" },
  created_at_ms: 9,
};

test("a spend card is read as the engine lists it, with or without a price", () => {
  const unpriced = { ...SPEND, id: "spend-9a1b", model_name: undefined, input_price: undefined, output_price: undefined, price_list: undefined };
  assert.deepEqual(readCards({ cards: [SPEND, unpriced] }).cards, [SPEND, unpriced]);
});

const SPEND_REFUSED: readonly (readonly [string, unknown])[] = [
  ["an unknown field", { ...SPEND, state: "approved" }],
  ["a NUL in the quest", { ...SPEND, quest: `Add${character(0)}Allow it` }],
  ["a right-to-left override in the provider's name", { ...SPEND, provider_name: `OpenRouter${character(0x202e)}` }],
  ["a negative price", { ...SPEND, input_price: -1 }],
  ["a currency that is not three capital letters", { ...SPEND, price_list: { source: "a list", dated_ms: 5, currency: "usd" } }],
  ["no quest", { ...SPEND, quest: undefined }],
];

for (const [name, card] of SPEND_REFUSED) {
  test(`a spend card with ${name} is not read, and can still be declined`, () => {
    isUnreadable(card);
  });
}

test("an unreadable spend card is dismissed by declining it", () => {
  assert.deepEqual(readCards({ cards: [{ ...SPEND, state: "approved" }] }).cards, [{ kind: "unreadable", id: "spend-4f2c", of: "spend", can_decline: true, created_at_ms: 9 }]);
});

test("standing approvals stay out of the decision queue and require a confirmed model", () => {
  const listed = readCards({ cards: [KEY], spend_approvals: [SPEND] });

  assert.deepEqual(listed.cards, [KEY]);
  assert.deepEqual(listed.spendApprovals, [SPEND]);
});

for (const [name, quest, shown] of [
  ["an emoji", `Fix login ${character(0x26a0)}${character(0xfe0f)}`, `Fix login ${character(0x26a0)}`],
  ["a joiner", `Fix log${character(0x200d)}in`, "Fix login"],
  ["a newline", `Fix${character(10)}login`, "Fix login"],
  ["only a joiner", character(0x200d), "Untitled quest"],
  ["direction and control characters", `Fix ${character(0x202e)}log${character(7)}in`, "Fix login"],
]) {
  test(`a pending spend card with ${name} keeps its actions and a plain quest title`, () => {
    const { cards } = readCards({ cards: [{ ...SPEND, quest }] });

    assert.deepEqual(cards, [{ ...SPEND, quest: shown }]);
  });

  test(`a standing approval with ${name} leaves every owner card readable`, () => {
    const cards = [SIGN_IN, KEY, CODE, SPEND];
    const approval = { ...SPEND, id: "approved", quest };

    const listed = readCards({ cards, spend_approvals: [approval] });

    assert.deepEqual(listed.cards, cards);
    assert.deepEqual(listed.spendApprovals, [{ ...approval, quest: shown }]);
  });
}

test("an unreadable approval keeps just its withdrawal identity and leaves the others intact", () => {
  const damaged = { ...SPEND, id: "damaged", model: undefined };

  const listed = readCards({ cards: [SIGN_IN, KEY, CODE], spend_approvals: [damaged, SPEND] });

  assert.deepEqual(listed.cards, [SIGN_IN, KEY, CODE]);
  assert.deepEqual(listed.spendApprovals, [{ kind: "unreadable", id: damaged.id, task_id: damaged.task_id }, SPEND]);
});

test("an approval without a safe withdrawal identity cannot hide the feed or supply a button", () => {
  const broken = [null, { ...SPEND, id: ".." }, { ...SPEND, task_id: "bad/path" }];

  const listed = readCards({ cards: [KEY], spend_approvals: [...broken, SPEND] });

  assert.deepEqual(listed.cards, [KEY]);
  assert.deepEqual(listed.spendApprovals, [SPEND]);
});

test("the owner can read a full list of standing approvals alongside pending cards", () => {
  const approvals = Array.from({ length: 64 }, (_, index) => ({ ...SPEND, id: `spend-${index}` }));

  const listed = readCards({ cards: [KEY, BUDGET, SPEND], spend_approvals: approvals });

  assert.deepEqual(listed.cards, [KEY, BUDGET, SPEND]);
  assert.deepEqual(listed.spendApprovals, approvals);
});

test("an approval over the field limit keeps withdrawal without reading its details", () => {
  const approval = { ...SPEND, extra: 1, another: 2 };
  Object.defineProperty(approval, "quest", { get: () => assert.fail("read an oversized approval") });

  const listed = readCards({ cards: [KEY], spend_approvals: [approval] });

  assert.deepEqual(listed.cards, [KEY]);
  assert.deepEqual(listed.spendApprovals, [{ kind: "unreadable", id: SPEND.id, task_id: SPEND.task_id }]);
});
