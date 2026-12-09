import assert from "node:assert/strict";
import test from "node:test";
import { createBrowserClient, readNotice } from "./browser-api.ts";
import { ApiError } from "./client.ts";

type Call = { path: string; options: RequestInit };

async function withResponses<Result>(responses: readonly { status?: number; body: unknown }[], run: (calls: Call[]) => Promise<Result>): Promise<Result> {
  const calls: Call[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, options) => {
    const response = responses[calls.length] ?? responses[responses.length - 1];
    calls.push({ path: String(input), options: options ?? {} });
    return new Response(JSON.stringify(response.body), { status: response.status ?? 200 });
  };
  try {
    return await run(calls);
  } finally {
    globalThis.fetch = original;
  }
}

const TICKET = ["fixture", "ticket", 7].join("-");
const OWNER = ["owner", "pass"].join("-");

test("a ticket is asked for with the owner's header only and names the project's socket", async () => {
  const ticket = { ticket: TICKET, path: "/v2/browsers/atlas/ws" };
  await withResponses([{ body: ticket }], async (calls) => {
    const received = await createBrowserClient(OWNER).ticket("atlas");
    assert.equal(calls[0].path, "/v2/browsers/atlas/ticket");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), {});
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
    assert.ok(!calls[0].path.includes(OWNER));
    assert.deepEqual(received, ticket);
  });
});

test("a project name is escaped in the ticket and socket paths", async () => {
  await withResponses([{ body: { ticket: TICKET, path: "/v2/browsers/a%20b/ws" } }], async (calls) => {
    await createBrowserClient(OWNER).ticket("a b");
    assert.equal(calls[0].path, "/v2/browsers/a%20b/ticket");
  });
});

const BAD_TICKETS: readonly (readonly [string, Record<string, unknown>])[] = [
  ["another project's socket", { path: "/v2/browsers/studio/ws" }],
  ["another site", { path: "//example.org/v2/browsers/atlas/ws" }],
  ["a ticket with spaces", { ticket: "a b" }],
  ["an empty ticket", { ticket: "" }],
  ["no path", { path: undefined }],
];

for (const [name, change] of BAD_TICKETS) {
  test(`a ticket with ${name} is refused`, async () => {
    await withResponses([{ body: { ticket: TICKET, path: "/v2/browsers/atlas/ws", ...change } }], async () => {
      await assert.rejects(createBrowserClient(OWNER).ticket("atlas"));
    });
  });
}

for (const status of [404, 409, 500]) {
  test(`a ticket answered with ${status} fails with that status`, async () => {
    await withResponses([{ status, body: { error: "refused" } }], async () => {
      await assert.rejects(createBrowserClient(OWNER).ticket("atlas"), (error: unknown) => error instanceof ApiError && error.status === status);
    });
  });
}

const PIP_TAB = { id: "pip-1", owner: "goblin", chat_id: "pip-chat", title: "Sign in", address: "http://localhost:3000/login" };
const MY_TAB = { id: "you-1", owner: "you", chat_id: null, title: "", address: "about:blank" };
const PAGE = { type: "page", tab: "pip-1", address: "http://localhost:3000/login", can_back: true, can_forward: false, local: true, started_by_chat_id: "pip-chat" };
const DRIVER = { type: "driver", tab: "pip-1", who: "goblin", chat_id: "pip-chat", tool: "browser_click", refused: 0 };
const tabsOf = (tabs: readonly unknown[], shown: string | null) => ({ type: "tabs", tabs, shown });
const ownTabs = (count: number) => Array.from({ length: count }, (_, index) => ({ ...MY_TAB, id: `you-${index}` }));
const goblinTabs = (count: number) => Array.from({ length: count }, (_, index) => ({ ...PIP_TAB, id: `pip-${index}` }));

const NOTICE_CASES: readonly (readonly [string, unknown, unknown])[] = [
  ["the page size", { type: "ready", width: 1280, height: 800 }, { type: "ready", width: 1280, height: 800 }],
  ["a goblin's tab and one of yours", tabsOf([PIP_TAB, MY_TAB], "pip-1"), tabsOf([PIP_TAB, MY_TAB], "pip-1")],
  ["no tabs", tabsOf([], null), tabsOf([], null)],
  ["four tabs of yours and four goblin tabs", tabsOf([...ownTabs(4), ...goblinTabs(4)], "you-0"), tabsOf([...ownTabs(4), ...goblinTabs(4)], "you-0")],
  ["a fifth tab of yours", tabsOf(ownTabs(5), "you-0"), null],
  ["a fifth goblin tab", tabsOf(goblinTabs(5), "pip-0"), null],
  ["two tabs with one id", tabsOf([PIP_TAB, { ...MY_TAB, id: "pip-1" }], "pip-1"), null],
  ["a shown tab that is not listed", tabsOf([PIP_TAB], "pip-2"), null],
  ["tabs with none shown", tabsOf([PIP_TAB], null), null],
  ["a shown tab with no tabs", tabsOf([], "pip-1"), null],
  ["a goblin tab that names no goblin", tabsOf([{ ...PIP_TAB, chat_id: null }], "pip-1"), null],
  ["your tab that names a goblin", tabsOf([{ ...MY_TAB, chat_id: "pip-chat" }], "you-1"), null],
  ["a tab owned by someone else", tabsOf([{ ...PIP_TAB, owner: "admin" }], "pip-1"), null],
  ["a tab id with a slash", tabsOf([{ ...PIP_TAB, id: "../x" }], "../x"), null],
  ["a tab with an unknown field", tabsOf([{ ...PIP_TAB, html: "<b>x</b>" }], "pip-1"), null],
  ["a title of 256 characters", tabsOf([{ ...PIP_TAB, title: "t".repeat(256) }], "pip-1"), tabsOf([{ ...PIP_TAB, title: "t".repeat(256) }], "pip-1")],
  ["a title of 257 characters", tabsOf([{ ...PIP_TAB, title: "t".repeat(257) }], "pip-1"), null],
  ["a title with a line break", tabsOf([{ ...PIP_TAB, title: `Sign in${String.fromCharCode(10)}now` }], "pip-1"), null],
  ["an address of 4097 characters", tabsOf([{ ...PIP_TAB, address: `http://localhost/${"a".repeat(4080)}` }], "pip-1"), null],
  ["the page of a tab", PAGE, PAGE],
  ["a page that is no site of this project", { ...PAGE, local: false, started_by_chat_id: null }, { ...PAGE, local: false, started_by_chat_id: null }],
  ["a page that is not on this machine", { ...PAGE, address: "https://example.org/", local: null }, { ...PAGE, address: "https://example.org/", local: null }],
  ["a page with no tab", { ...PAGE, tab: undefined }, null],
  ["a page in the old shape", { type: "page", address: "http://localhost:3000/login" }, null],
  ["a page whose address turns text around", { ...PAGE, address: `http://localhost:3000/${String.fromCharCode(0x202e)}nigol` }, null],
  ["a page that may go back as text", { ...PAGE, can_back: "yes" }, null],
  ["a page with an unknown field", { ...PAGE, frame: "<img src=x>" }, null],
  ["a goblin at work in its tab", DRIVER, DRIVER],
  ["you in control of a goblin's tab", { ...DRIVER, who: "owner", tool: null, refused: 2 }, { ...DRIVER, who: "owner", tool: null, refused: 2 }],
  ["nobody at work in a tab", { ...DRIVER, who: "nobody", chat_id: null, tool: null }, { ...DRIVER, who: "nobody", chat_id: null, tool: null }],
  ["a driver with no tab", { ...DRIVER, tab: undefined }, null],
  ["a driver who is someone else", { ...DRIVER, who: "admin" }, null],
  ["a driver with no refused count", { ...DRIVER, refused: undefined }, null],
  ["a negative refused count", { ...DRIVER, refused: -1 }, null],
  ["the browser closing", { type: "closed", reason: "the session ended" }, { type: "closed", reason: "the session ended" }],
  [
    "an address the engine refuses",
    { type: "refused", address: "file:///etc/hosts", reason: "Files do not open here" },
    { type: "refused", address: "file:///etc/hosts", reason: "Files do not open here" },
  ],
  ["a refusal with no reason", { type: "refused", address: "http://127.0.0.1:9222/", reason: "" }, null],
  ["a refusal with no address", { type: "refused", reason: "no" }, null],
  ["a zero width page", { type: "ready", width: 0, height: 800 }, null],
  ["a fractional width page", { type: "ready", width: 1.5, height: 800 }, null],
  ["a page wider than 16384", { type: "ready", width: 20000, height: 800 }, null],
  ["a closing with no reason", { type: "closed" }, null],
  ["a frame sent as text", { type: "frame", data: "<img src=x>" }, null],
  ["a list", [], null],
];

for (const [name, sent, expected] of NOTICE_CASES) {
  test(`${name} reads as ${expected === null ? "nothing" : "itself"}`, () => {
    assert.deepEqual(readNotice(JSON.stringify(sent)), expected);
  });
}

test("text that is not a message reads as nothing", () => {
  assert.equal(readNotice("not json"), null);
});
