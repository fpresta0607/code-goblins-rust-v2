import assert from "node:assert/strict";
import test from "node:test";
import { createTerminalClient, inputFrame, readNotice, terminalSocketUrl, TERMINAL_PROTOCOL } from "./terminal-api.ts";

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

const SESSION = {
  id: "terminal-1",
  cwd: "/projects/atlas",
  core_id: "core",
  address: "terminal-address",
  launch_state: "running",
  resources: { memory_bytes: 1, cpu_slots: 1, disk_bytes: 1, max_processes: 1, enforcement: "admission_only" },
  priority: 0,
  queue_reasons: [],
  terminal: { argv: ["never", "shown"] },
  verification: "not_run",
  reservation_held: true,
  last_error: null,
  unresolved_operations: [],
  created_at_ms: 1,
  updated_at_ms: 2,
};

test("the session list keeps only what the terminal tile reads", async () => {
  await withResponses([{ body: { sessions: [SESSION] } }], async (calls) => {
    const sessions = await createTerminalClient("token").sessions();
    assert.equal(calls[0].path, "/v2/sessions");
    assert.deepEqual(sessions, [
      { id: "terminal-1", cwd: "/projects/atlas", address: "terminal-address", launch_state: "running", queue_reasons: [], last_error: null, unresolved_operations: [], created_at_ms: 1 },
    ]);
  });
});

test("a session without unresolved operations reads as none", async () => {
  const { unresolved_operations: _omitted, ...older } = SESSION;
  await withResponses([{ body: { sessions: [older] } }], async () => {
    const [session] = await createTerminalClient("token").sessions();
    assert.deepEqual(session.unresolved_operations, []);
  });
});

test("a malformed session list is refused", async () => {
  await withResponses([{ body: { sessions: [{ ...SESSION, launch_state: 3 }] } }], async () => {
    await assert.rejects(createTerminalClient("token").sessions());
  });
});

test("starting a terminal posts its identity, folder and shell, and nothing else", async () => {
  await withResponses([{ body: { session: { ...SESSION, launch_state: "queued", address: null } } }], async (calls) => {
    const session = await createTerminalClient("token").start({ id: "terminal-2", cwd: "/projects/atlas", argv: ["bash"] });
    assert.equal(calls[0].path, "/v2/sessions");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { id: "terminal-2", cwd: "/projects/atlas", argv: ["bash"] });
    assert.equal(session.launch_state, "queued");
  });
});

test("a ticket is asked for with the screen size and carries the token in a header only", async () => {
  const ticket = { ticket: "abc123", protocol: TERMINAL_PROTOCOL, path: "/v2/sessions/terminal-1/terminal/ws", observe: false };
  await withResponses([{ body: ticket }], async (calls) => {
    const received = await createTerminalClient("token").ticket("terminal-1", 80, 24, false);
    assert.equal(calls[0].path, "/v2/sessions/terminal-1/terminal/ticket");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { cols: 80, rows: 24, observe: false });
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), "token");
    assert.ok(!calls[0].path.includes("token"));
    assert.deepEqual(received, ticket);
  });
});

const BAD_TICKETS: readonly (readonly [string, Record<string, unknown>])[] = [
  ["another protocol", { protocol: "other" }],
  ["another session's path", { path: "/v2/sessions/terminal-9/terminal/ws" }],
  ["another site", { path: "//example.org/v2/sessions/terminal-1/terminal/ws" }],
  ["a ticket with spaces", { ticket: "a b" }],
  ["an empty ticket", { ticket: "" }],
];

for (const [name, change] of BAD_TICKETS) {
  test(`a ticket with ${name} is refused`, async () => {
    const ticket = { ticket: "abc123", protocol: TERMINAL_PROTOCOL, path: "/v2/sessions/terminal-1/terminal/ws", observe: false, ...change };
    await withResponses([{ body: ticket }], async () => {
      await assert.rejects(createTerminalClient("token").ticket("terminal-1", 80, 24, false));
    });
  });
}

test("a session name is escaped in every path", async () => {
  const ticket = { ticket: "abc", protocol: TERMINAL_PROTOCOL, path: "/v2/sessions/a%20b/terminal/ws", observe: true };
  await withResponses([{ body: ticket }], async (calls) => {
    await createTerminalClient("token").ticket("a b", 2, 1, true);
    assert.equal(calls[0].path, "/v2/sessions/a%20b/terminal/ticket");
  });
});

const SOCKET_CASES: readonly (readonly [string, string])[] = [
  ["http://127.0.0.1:49000/#legacy", "ws://127.0.0.1:49000/v2/sessions/terminal-1/terminal/ws"],
  ["https://goblins.example/", "wss://goblins.example/v2/sessions/terminal-1/terminal/ws"],
];

for (const [page, expected] of SOCKET_CASES) {
  test(`the socket for a page at ${page} is ${expected}`, () => {
    assert.equal(terminalSocketUrl("/v2/sessions/terminal-1/terminal/ws", page), expected);
  });
}

const NOTICE_CASES: readonly (readonly [string, unknown])[] = [
  ['{"type":"ready","cols":80,"rows":24,"observe":false}', { type: "ready", cols: 80, rows: 24, observe: false }],
  ['{"type":"size","cols":100,"rows":30,"leader":true}', { type: "size", cols: 100, rows: 30, leader: true }],
  ['{"type":"closed","reason":{"reason":"detached"}}', { type: "closed", reason: { reason: "detached" } }],
  ['{"type":"closed","reason":"exited"}', { type: "closed", reason: "exited" }],
  ['{"type":"ready","cols":0,"rows":24,"observe":false}', null],
  ['{"type":"size","cols":1001,"rows":24,"leader":false}', null],
  ['{"type":"ready"}', null],
  ['{"type":"output","data":"<b>x</b>"}', null],
  ["not json", null],
  ["[]", null],
];

for (const [text, expected] of NOTICE_CASES) {
  test(`the notice ${text} reads as ${JSON.stringify(expected)}`, () => {
    assert.deepEqual(readNotice(text), expected);
  });
}

test("typed input becomes one input frame", () => {
  assert.deepEqual(inputFrame("ls\r"), { type: "input", data: "ls\r" });
});

test("input over 64 KiB is held back rather than cut", () => {
  assert.equal(inputFrame("x".repeat(64 * 1024 + 1)), null);
  assert.deepEqual(inputFrame("x".repeat(64 * 1024)), { type: "input", data: "x".repeat(64 * 1024) });
});

test("the input limit counts bytes, not characters", () => {
  assert.equal(inputFrame("é".repeat(32 * 1024 + 1)), null);
});
