import test from "node:test";
import assert from "node:assert/strict";
import { isCleanEnd, isRunWaiting, readCard, readCards, type ElicitationCard, type KeyCard, type RunCard, type SignInCard } from "./owner-cards-api.ts";

const character = (code: number) => String.fromCharCode(code);

const RUN: RunCard = {
  kind: "run",
  id: "run-build",
  digest: "a".repeat(64),
  project_id: "atlas",
  folder: "/projects/atlas",
  program: "/usr/bin/npm",
  argv: ["npm", "run", "build"],
  needs_typing: false,
  why: "Check the site builds",
  changes: "Writes the dist folder",
  notice: "Files this command reads are not checked",
  asked_by: { role: "ceo", chat_id: "ceo-chat" },
  limits: { seconds: 600, output_bytes: 1048576 },
  state: "waiting",
  lines: [],
  created_at_ms: 1,
  updated_at_ms: 1,
};

const run = (parts: Record<string, unknown>) => ({ ...RUN, ...parts });

test("a run card the engine lists is read as it is", () => {
  assert.deepEqual(readCards({ cards: [RUN] }), [RUN]);
  assert.deepEqual(readCard({ card: RUN }, "run-build"), RUN);
});

const REFUSED: readonly (readonly [string, unknown])[] = [
  ["an unknown field", run({ approved: true })],
  ["an unknown kind", run({ kind: "shell" })],
  ["a bell in an argument", run({ argv: ["npm", `build${character(7)}`] })],
  ["a right-to-left override in an argument", run({ argv: ["cp", `gpj.${character(0x202e)}exe`] })],
  ["a zero width space in the folder", run({ folder: `/projects/atlas${character(0x200b)}` })],
  ["a soft hyphen in why", run({ why: `Check${character(0xad)} the build` })],
  ["a line break in what it changes", run({ changes: `Writes${character(10)}dist` })],
  ["a no-break space in an argument", run({ argv: ["npm", `run${character(0xa0)}build`] })],
  ["an argument that ends in a space", run({ argv: ["npm", "run "] })],
  ["an empty command", run({ argv: [] })],
  ["thirty-three arguments", run({ argv: Array.from({ length: 33 }, () => "x") })],
  ["a long why", run({ why: "x".repeat(241) })],
  ["no program", run({ program: undefined })],
  ["a zero width space in the program", run({ program: `/usr/bin/np${character(0x200b)}m` })],
  ["limits on a command that needs typing", run({ needs_typing: true })],
  ["an end on a card that waits", run({ end: { how: "exited", code: 0 } })],
  ["an ended card with no end", run({ state: "ended" })],
  ["a press by someone else", run({ state: "running", pressed: { by: "ceo", client: "window-a", at_ms: 2 } })],
  ["a short digest", run({ digest: "abc" })],
  ["a hidden character in a last line", run({ state: "running", lines: [`ok${character(0x1b)}[31m`] })],
];

const isUnreadable = (card: unknown) => assert.deepEqual(readCards({ cards: [card] }).map((read) => read.kind), ["unreadable"]);

for (const [name, card] of REFUSED) {
  test(`a card with ${name} is not read`, () => {
    isUnreadable(card);
  });
}

test("one card that cannot be read leaves the others readable and can still be declined", () => {
  const bad = run({ id: "run-bad", why: `Check${character(0x2065)} the build` });

  assert.deepEqual(readCards({ cards: [bad, RUN] }), [{ kind: "unreadable", id: "run-bad", of: "run", digest: RUN.digest, is_over: false, can_decline: true, created_at_ms: 1 }, RUN]);
});

const UNREADABLE: readonly (readonly [string, unknown, Record<string, unknown>])[] = [
  ["a run that is over", run({ state: "ended" }), { of: "run", is_over: true, can_decline: true }],
  ["a sign-in, which the engine alone closes", { kind: "sign_in", id: "sign-in-codex-default" }, { of: "sign_in", can_decline: false }],
  ["an agent's question", { kind: "elicitation", id: "ask-1" }, { of: "elicitation", can_decline: true }],
  ["a card with no usable id", { kind: "run", id: "../x" }, { id: "unreadable-0", can_decline: false }],
  ["something that is not a card", 7, { id: "unreadable-0", of: null, can_decline: false }],
];

for (const [name, card, expected] of UNREADABLE) {
  test(`an unreadable ${name} says what can be done with it`, () => {
    const [read] = readCards({ cards: [card] });

    assert.deepEqual(Object.fromEntries(Object.keys(expected).map((key) => [key, (read as Record<string, unknown>)[key]])), expected);
  });
}

test("a pressed card says whether the owner sends its output to the asker", () => {
  const pressed = run({ state: "running", pressed: { by: "owner", client: "window-a", at_ms: 2, sends_output: true } });

  assert.deepEqual(readCards({ cards: [pressed] }), [pressed]);
  assert.equal(readCards({ cards: [run({ state: "running", pressed: { by: "owner", client: "window-a", at_ms: 2 } })] })[0].kind, "unreadable");
});

test("a reply with two cards of the same id or an unknown field is refused", () => {
  assert.throws(() => readCards({ cards: [RUN, RUN] }), /does not understand/);
  assert.throws(() => readCards({ cards: [], next: 1 }), /does not understand/);
});

test("a card answered for another card is refused", () => {
  assert.throws(() => readCard({ card: RUN }, "run-other"), /does not understand/);
});

const WAITING_CASES: readonly (readonly [string, Partial<RunCard>, boolean])[] = [
  ["waits for the owner", { state: "waiting" }, true],
  ["runs", { state: "running" }, false],
  ["ended cleanly", { state: "ended", end: { how: "exited", code: 0 } }, false],
  ["failed", { state: "ended", end: { how: "exited", code: 2 } }, true],
  ["hit its time limit", { state: "ended", end: { how: "time_limit", seconds: 600 } }, true],
  ["is uncertain", { state: "uncertain", end: { how: "uncertain", reason: "the engine stopped" } }, true],
  ["was declined", { state: "declined" }, false],
];

for (const [name, parts, expected] of WAITING_CASES) {
  test(`a run card that ${name} ${expected ? "waits" : "does not wait"} in the queue`, () => {
    assert.equal(isRunWaiting({ ...RUN, ...parts }), expected);
  });
}

test("only an exit status of zero is a clean end", () => {
  assert.equal(isCleanEnd({ ...RUN, state: "ended", end: { how: "exited", code: 0 } }), true);
  assert.equal(isCleanEnd({ ...RUN, state: "ended", end: { how: "signalled" } }), false);
});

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

test("a sign-in card is read beside a run card", () => {
  assert.deepEqual(readCards({ cards: [RUN, SIGN_IN] }), [RUN, SIGN_IN]);
  assert.deepEqual(readCards({ cards: [{ ...SIGN_IN, session_id: "agent-sign-in-codex" }] })[0], { ...SIGN_IN, session_id: "agent-sign-in-codex" });
});

const SIGN_IN_REFUSED: readonly (readonly [string, unknown])[] = [
  ["an unknown field", { ...SIGN_IN, link: "https://example.test" }],
  ["a right-to-left override in the agent's name", { ...SIGN_IN, agent_name: `Codex${character(0x202e)}` }],
  ["a line break in the reason", { ...SIGN_IN, reason: `expired${character(10)}again` }],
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
  ask: { kind: "field", label: "Sign-in code" },
  created_at_ms: 7,
};

test("an agent's address as long as the engine takes is read", () => {
  const url = `https://login.example.com/${"a".repeat(4000)}`;
  const address: ElicitationCard = { ...CODE, ask: { kind: "address", url, host: "login.example.com" } };

  assert.deepEqual(readCards({ cards: [address] }), [address]);
});

test("an agent's request for a field or an address is read as the engine lists it", () => {
  const address: ElicitationCard = { ...CODE, id: "ask-2", ask: { kind: "address", url: "https://login.example.com/device", host: "login.example.com" } };

  assert.deepEqual(readCards({ cards: [CODE, address] }), [CODE, address]);
});

const ASK_REFUSED: readonly (readonly [string, unknown])[] = [
  ["a typed value", { ...CODE, value: "typed" }],
  ["an address that is not https", { ...CODE, ask: { kind: "address", url: "http://login.example.com/device", host: "login.example.com" } }],
  ["a script address", { ...CODE, ask: { kind: "address", url: "javascript:alert(1)", host: "login.example.com" } }],
  ["a host that is not the address's own", { ...CODE, ask: { kind: "address", url: "https://elsewhere.example.com/device", host: "login.example.com" } }],
  ["an unknown kind of question", { ...CODE, ask: { kind: "choice", label: "Pick" } }],
  ["a right-to-left override in the message", { ...CODE, message: `Enter${character(0x202e)}` }],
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

test("a key card is read for a provider key and for a project secret", () => {
  const secret: KeyCard = { ...KEY, id: "key-payments", need: { kind: "project_secret", variable: "PAYMENTS_SECRET", agent_ids: ["claude-code"] } };
  const shared: KeyCard = { ...KEY, id: "key-shared", need: { kind: "project_secret", variable: "PAYMENTS_SECRET", agent_ids: [] } };
  assert.deepEqual(readCards({ cards: [KEY, secret, shared] }), [KEY, secret, shared]);
});

const KEY_REFUSED: readonly (readonly [string, unknown])[] = [
  ["no line saying who receives it", { ...KEY, receives: undefined }],
  ["a value", { ...KEY, value: "typed by the goblin" }],
  ["a value inside what it needs", { ...KEY, need: { ...KEY.need, value: "typed by the goblin" } }],
  ["a variable name with a space", { ...KEY, need: { kind: "project_secret", variable: "MY KEY" } }],
  ["a right-to-left override in why", { ...KEY, why: `Make${character(0x202e)} it` }],
  ["both a provider and a variable", { ...KEY, need: { kind: "provider_key", provider: "openrouter", provider_name: "OpenRouter", variable: "X" } }],
];

for (const [name, card] of KEY_REFUSED) {
  test(`a key card with ${name} is not read`, () => {
    isUnreadable(card);
  });
}
