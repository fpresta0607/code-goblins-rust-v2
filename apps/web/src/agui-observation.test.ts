import test from "node:test";
import assert from "node:assert/strict";
import { observeJournal } from "./agui-observation.ts";
import type { ChatEvent } from "./workspace-api.ts";

const started = { type: "RUN_STARTED", threadId: "c", runId: "t" };
const row = (seq: number, kind = "text_delta", text: string | null = "Hello 🟢") =>
  ({ seq, turn_id: "t", kind, text, data: {}, created_at_ms: 1 });
const raw = (seq: number) => ({ type: "RAW", source: "goblins.journal", event: row(seq, "usage", null) });

function sse(frames: unknown[], chunk = 11): ReadableStream<Uint8Array> {
  const bytes = new TextEncoder().encode(frames.map(frame => "data: " + JSON.stringify(frame) + "\n\n").join(""));
  return new ReadableStream<Uint8Array>({ start(controller) {
    for (let i = 0; i < bytes.length; i += chunk) controller.enqueue(bytes.slice(i, i + chunk));
    controller.close();
  } });
}

async function observe(frames: unknown[], after = 0, options: { contentType?: string; status?: number; signal?: AbortSignal } = {}) {
  const requests: { url: string; init: RequestInit }[] = [];
  const published: ChatEvent[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    requests.push({ url: String(url), init: init ?? {} });
    return new Response(sse(frames), { status: options.status ?? 200, headers: { "content-type": options.contentType ?? "text/event-stream" } });
  };
  try {
    const error = await observeJournal("/v2/chats/c/turns/t/agui", "token-value", "c", "t", after,
      options.signal ?? new AbortController().signal, rows => published.push(...rows)).then(() => undefined, (caught: unknown) => caught);
    return { error, requests, published };
  } finally {
    globalThis.fetch = original;
  }
}

test("standard events carry each journal row once and a reconnect names the last one", async () => {
  const frames = [
    started,
    { type: "STATE_SNAPSHOT", snapshot: { turnState: "running", telemetry: {} } },
    { type: "TEXT_MESSAGE_START", messageId: "c:t:text:3", role: "assistant" },
    { type: "TEXT_MESSAGE_CONTENT", messageId: "c:t:text:3", delta: "Hello 🟢", rawEvent: row(3) },
    { type: "TEXT_MESSAGE_END", messageId: "c:t:text:3" },
    { type: "TOOL_CALL_START", toolCallId: "c:t:tool:a", toolCallName: "Read", parentMessageId: "c:t:text:3" },
    { type: "TOOL_CALL_ARGS", toolCallId: "c:t:tool:a", delta: "{}" },
    { type: "TOOL_CALL_END", toolCallId: "c:t:tool:a", rawEvent: row(4, "tool_start", null) },
    { type: "RAW", source: "another.system", event: { seq: 9 } },
    raw(5),
    { type: "RUN_FINISHED", threadId: "c", runId: "t", outcome: { type: "success" } },
  ];
  const { error, requests, published } = await observe(frames, 2);
  assert.equal(error, undefined);
  assert.deepEqual(published.map(event => event.seq), [3, 4, 5]);
  assert.deepEqual(published[0], row(3));
  assert.equal(requests.length, 1);
  assert.equal(requests[0].url, "/v2/chats/c/turns/t/agui");
  const headers = requests[0].init.headers as Record<string, string>;
  assert.equal(headers["Last-Event-ID"], "2");
  assert.equal(headers["X-Goblins-Token"], "token-value");

  const fresh = await observe([started, raw(1)]);
  assert.equal(fresh.error, undefined);
  assert.equal((fresh.requests[0].init.headers as Record<string, string>)["Last-Event-ID"], undefined);
  assert.deepEqual(fresh.published.map(event => event.seq), [1]);
});

test("a wrong run, a gap or a foreign row commits nothing past the last valid row", async () => {
  for (const [frames, valid] of [
    [[{ ...started, runId: "other" }, raw(1)], []],
    [[started, raw(2)], []],
    [[started, raw(1), { ...raw(2), event: { ...row(2), turn_id: "other" } }], [1]],
    [[started, raw(1), { ...raw(2), event: { ...row(2), data: [] } }], [1]],
  ] as [unknown[], number[]][]) {
    const { error, published } = await observe(frames);
    assert.ok(error instanceof Error);
    assert.deepEqual(published.map(event => event.seq), valid);
  }
});

test("a refused or non-streaming answer is not an observation", async () => {
  for (const options of [{ status: 400 }, { contentType: "application/json" }]) {
    const { error, published } = await observe([started, raw(1)], 0, options);
    assert.match(String(error), /AG-UI observation unavailable/);
    assert.equal(published.length, 0);
  }
});

test("an aborted observation never publishes rows", async () => {
  const controller = new AbortController();
  controller.abort();
  const { published } = await observe([started, raw(1)], 0, { signal: controller.signal });
  assert.equal(published.length, 0);
});

test("a dropped connection ends the observation after the rows it delivered", async () => {
  const bytes = new TextEncoder().encode([started, raw(1)].map(frame => "data: " + JSON.stringify(frame) + "\n\n").join(""));
  const original = globalThis.fetch;
  let delivered = false;
  globalThis.fetch = async () => new Response(new ReadableStream<Uint8Array>({ pull(controller) {
    if (delivered) controller.error(new Error("connection reset"));
    else controller.enqueue(bytes);
    delivered = true;
  } }), { headers: { "content-type": "text/event-stream" } });
  const published: ChatEvent[] = [];
  try {
    await observeJournal("/v2/chats/c/turns/t/agui", "token-value", "c", "t", 0, new AbortController().signal, rows => published.push(...rows));
  } finally {
    globalThis.fetch = original;
  }
  assert.deepEqual(published.map(event => event.seq), [1]);
});
