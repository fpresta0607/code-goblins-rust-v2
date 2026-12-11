import { EventType, HttpAgent, type BaseEvent, type RawEvent } from "@ag-ui/client";
import type { ChatEvent } from "./workspace-api";

const IDLE_MS = 30_000;
const JOURNAL_SOURCE = "goblins.journal";
const record = (value: unknown): Record<string, unknown> | undefined =>
  value !== null && typeof value === "object" && !Array.isArray(value)
    ? value as Record<string, unknown> : undefined;

function untilIdle(source: ReadableStream<Uint8Array>): ReadableStream<Uint8Array> {
  const reader = source.getReader();
  return new ReadableStream<Uint8Array>({
    async pull(controller) {
      const timeout = setTimeout(() => { void reader.cancel().catch(() => {}); }, IDLE_MS);
      try {
        const chunk = await reader.read();
        if (chunk.done) controller.close();
        else controller.enqueue(chunk.value);
      } catch {
        // A dropped connection ends this observation like a closed one.
        controller.close();
      } finally {
        clearTimeout(timeout);
      }
    },
    cancel: reason => reader.cancel(reason),
  });
}

function journalRow(event: BaseEvent): unknown {
  if (event.type !== EventType.RAW) return event.rawEvent;
  const raw = event as RawEvent;
  return raw.source === JOURNAL_SOURCE ? raw.event : undefined;
}

/** Native chat reads the durable journal rows that the standard AG-UI
 * events of a run carry. Sequence and identity are checked before a row is
 * published, and a reconnect names the last published row. */
export async function observeJournal(
  path: string,
  token: string,
  chat: string,
  turn: string,
  after: number,
  signal: AbortSignal,
  publish: (rows: ChatEvent[]) => void,
): Promise<void> {
  const headers: Record<string, string> = { "X-Goblins-Token": token, Accept: "text/event-stream" };
  if (after > 0) headers["Last-Event-ID"] = String(after);
  const abortController = new AbortController();
  let cursor = after, started = false, failure: Error | undefined;
  let pending: ChatEvent[] = [];
  const fail = (message: string) => { failure ??= new Error(message); abortController.abort(); };
  const flush = () => {
    const rows = pending;
    pending = [];
    if (!rows.length || signal.aborted) return;
    try { publish(rows); } catch (error) { fail(error instanceof Error ? error.message : String(error)); }
  };
  const abort = () => abortController.abort();
  signal.addEventListener("abort", abort, { once: true });
  if (signal.aborted) abort();
  try {
    const response = await fetch(path, { headers, signal: abortController.signal, cache: "no-store", redirect: "error" });
    if (!response.ok || !response.body || !response.headers.get("content-type")?.startsWith("text/event-stream")) {
      await response.body?.cancel().catch(() => {});
      throw new Error("AG-UI observation unavailable.");
    }
    const body = untilIdle(response.body);
    const agent = new HttpAgent({ url: path, threadId: chat,
      fetch: async () => new Response(body, { status: response.status, headers: response.headers }) });
    await agent.runAgent({ runId: turn, abortController }, {
      onRunStartedEvent: ({ event }) => {
        if (event.threadId !== chat || event.runId !== turn) fail("AG-UI run identity mismatch.");
        else started = true;
      },
      onEvent: ({ event }) => {
        const candidate = journalRow(event);
        if (candidate === undefined || failure || signal.aborted) return;
        const row = record(candidate);
        if (!started || !row || row.turn_id !== turn || !Number.isSafeInteger(row.seq) || row.seq !== cursor + 1 ||
            typeof row.kind !== "string" || row.kind.length > 128 ||
            (row.text !== undefined && row.text !== null && typeof row.text !== "string") ||
            !record(row.data) || !Number.isSafeInteger(row.created_at_ms))
          return fail("AG-UI journal sequence or identity mismatch.");
        cursor++;
        if (!pending.length) queueMicrotask(flush);
        pending.push(row as unknown as ChatEvent);
      },
    });
  } finally {
    signal.removeEventListener("abort", abort);
  }
  flush();
  if (failure) throw failure;
}
