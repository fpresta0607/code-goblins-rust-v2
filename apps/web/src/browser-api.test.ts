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

const NOTICE_CASES: readonly (readonly [string, unknown])[] = [
  ['{"type":"ready","width":1280,"height":800}', { type: "ready", width: 1280, height: 800 }],
  ['{"type":"page","address":"http://localhost:3000/login"}', { type: "page", address: "http://localhost:3000/login" }],
  [
    '{"type":"driver","who":"goblin","chat_id":"pip-chat","tool":"browser_click","refused":0}',
    { type: "driver", who: "goblin", chat_id: "pip-chat", tool: "browser_click", refused: 0 },
  ],
  ['{"type":"driver","who":"owner","chat_id":"pip-chat","tool":null,"refused":2}', { type: "driver", who: "owner", chat_id: "pip-chat", tool: null, refused: 2 }],
  ['{"type":"driver","who":"nobody","chat_id":null,"tool":null,"refused":0}', { type: "driver", who: "nobody", chat_id: null, tool: null, refused: 0 }],
  ['{"type":"closed","reason":"the session ended"}', { type: "closed", reason: "the session ended" }],
  [
    '{"type":"refused","address":"http://127.0.0.1:49000/","reason":"The engine\'s own address does not open here"}',
    { type: "refused", address: "http://127.0.0.1:49000/", reason: "The engine's own address does not open here" },
  ],
  ['{"type":"refused","address":"http://127.0.0.1:9222/","reason":""}', null],
  ['{"type":"refused","reason":"no"}', null],
  ['{"type":"ready","width":0,"height":800}', null],
  ['{"type":"ready","width":1.5,"height":800}', null],
  ['{"type":"ready","width":20000,"height":800}', null],
  ['{"type":"page","address":7}', null],
  ['{"type":"driver","who":"admin","chat_id":null,"tool":null,"refused":0}', null],
  ['{"type":"driver","who":"goblin","chat_id":"pip-chat","tool":"browser_click"}', null],
  ['{"type":"driver","who":"owner","chat_id":null,"tool":null,"refused":-1}', null],
  ['{"type":"closed"}', null],
  ['{"type":"frame","data":"<img src=x>"}', null],
  ["not json", null],
  ["[]", null],
];

for (const [text, expected] of NOTICE_CASES) {
  test(`the message ${text} reads as ${JSON.stringify(expected)}`, () => {
    assert.deepEqual(readNotice(text), expected);
  });
}
