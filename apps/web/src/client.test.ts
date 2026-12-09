import assert from "node:assert/strict";
import test from "node:test";
import {
  ApiError,
  bytes,
  createClient,
  parseOverview,
  parseSessions,
  socketUrl,
  statusLabel,
} from "./client.ts";

test("unknown measurements remain unknown and completed processes are not verified", () => {
  assert.equal(bytes(null), "Unknown");
  assert.equal(bytes(undefined), "Unknown");
  assert.equal(bytes(Number.NaN), "Unknown");
  assert.equal(bytes(0), "0 MiB");
  assert.equal(
    statusLabel({ launch_state: "finished", terminal: { exit_code: 0 } }),
    "Finished",
  );
  assert.equal(
    statusLabel({ launch_state: "uncertain", terminal: null }),
    "Needs reconciliation",
  );
});

test("an unrelated legacy board response cannot be mistaken for V2 sessions", () => {
  assert.throws(() => parseSessions({ tasks: [] }), /did not return sessions/);
  assert.throws(
    () => parseSessions({ sessions: [{ id: "one", launch_state: "running" }] }),
    /incompatible/,
  );
  assert.throws(() => parseOverview({ usedMemory: 0 }), /invalid response/);
});

test("mutating input stays bound to its exact session and operation ID", async () => {
  const calls: { path: string; options: RequestInit }[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, options) => {
    calls.push({ path: String(input), options: options || {} });
    return new Response(
      JSON.stringify({ error: "operation outcome is uncertain" }),
      { status: 409 },
    );
  };
  try {
    const client = createClient("local-secret");
    for (let n = 0; n < 2; n += 1) {
      await assert.rejects(
        client.action("session one", "send", "operation-1", "do the work"),
        (error: unknown) => error instanceof ApiError && error.status === 409,
      );
    }
    assert.equal(calls.length, 2);
    assert.equal(calls[0].path, "/v2/sessions/session%20one/send");
    assert.equal(calls[0].options.body, calls[1].options.body);
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), {
      operation_id: "operation-1",
      text: "do the work",
    });
    assert.equal(
      new Headers(calls[0].options.headers).get("X-Goblins-Token"),
      "local-secret",
    );
    assert.equal(calls[0].options.redirect, "error");
    assert.ok(!calls[0].path.includes("secret"));
  } finally {
    globalThis.fetch = original;
  }
});

test("validation failures remain readable and a missing bootstrap never sends a request", async () => {
  const original = globalThis.fetch;
  let called = 0;
  globalThis.fetch = async () => {
    called += 1;
    return new Response("Invalid resource request", { status: 422 });
  };
  try {
    await assert.rejects(createClient("").sessions(), /Open Home/);
    assert.equal(called, 0);
    await assert.rejects(
      createClient("token").sessions(),
      /Invalid resource request/,
    );
    assert.equal(called, 1);
  } finally {
    globalThis.fetch = original;
  }
});

const SOCKET_CASES: readonly (readonly [string, string])[] = [
  ["http://127.0.0.1:49000/#legacy", "ws://127.0.0.1:49000/v2/sessions/terminal-1/terminal/ws"],
  ["https://goblins.example/", "wss://goblins.example/v2/sessions/terminal-1/terminal/ws"],
];

for (const [page, expected] of SOCKET_CASES) {
  test(`the socket for a page at ${page} is ${expected}`, () => {
    assert.equal(socketUrl("/v2/sessions/terminal-1/terminal/ws", page), expected);
  });
}
