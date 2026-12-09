import type { ChatEvent } from "./workspace-api";

const MAX_FRAME = 8 * 1024 * 1024;
const IDLE_MS = 30_000;
const record = (value: unknown): Record<string, unknown> | undefined =>
  value !== null && typeof value === "object" && !Array.isArray(value)
    ? value as Record<string, unknown> : undefined;

/** Native chat consumes the opt-in journal extension of the authenticated
 * AG-UI observation endpoint. Sequence and identity are checked before a
 * page is published. Standard events are not execution acknowledgments. */
export async function consumeJournalSse(
  body: ReadableStream<Uint8Array>,
  chat: string,
  turn: string,
  after: number,
  signal: AbortSignal,
  publish: (rows: ChatEvent[]) => void,
): Promise<void> {
  const reader = body.getReader();
  const decoder = new TextDecoder("utf-8", { fatal: true });
  let buffer = "", cursor = after, started = false, ready = false;
  let expired = false;
  const abort = () => { void reader.cancel().catch(() => {}); };
  signal.addEventListener("abort", abort, { once: true });
  if (signal.aborted) abort();
  try {
    while (!signal.aborted) {
      const timeout = setTimeout(() => { expired = true; abort(); }, IDLE_MS);
      let chunk: ReadableStreamReadResult<Uint8Array>;
      try { chunk = await reader.read(); } finally { clearTimeout(timeout); }
      if (signal.aborted) return;
      if (expired) throw new Error("AG-UI observation timed out.");
      if (chunk.done) {
        if (!ready || buffer.trim()) throw new Error("Incomplete AG-UI observation.");
        return;
      }
      buffer += decoder.decode(chunk.value, { stream: true });
      let boundary: RegExpMatchArray | null;
      const batch: ChatEvent[] = [];
      while ((boundary = buffer.match(/\r?\n\r?\n/)) && boundary.index !== undefined) {
        const frame = buffer.slice(0, boundary.index);
        buffer = buffer.slice(boundary.index + boundary[0].length);
        if (frame.length > MAX_FRAME) throw new Error("AG-UI frame exceeds observation budget.");
        const data = frame.split(/\r?\n/).filter(line => line.startsWith("data:"))
          .map(line => line.slice(5).replace(/^ /, "")).join("\n");
        if (!data) continue; // SSE keepalive/comments
        const event = record(JSON.parse(data));
        if (!event) throw new Error("Invalid AG-UI event.");
        if (!started) {
          if (event.type !== "RUN_STARTED" || event.threadId !== chat || event.runId !== turn)
            throw new Error("AG-UI run identity mismatch.");
          started = true;
          continue;
        }
        const value = record(event.value);
        if (!ready) {
          if (event.type !== "CUSTOM" || event.name !== "goblins.journal_ready" ||
              value?.version !== 1 || value.threadId !== chat || value.runId !== turn || value.after !== after)
            throw new Error("Controller does not support resumable AG-UI journal observation.");
          ready = true;
          continue;
        }
        if (event.type !== "CUSTOM" || event.name !== "goblins.journal_page") continue;
        if (value?.threadId !== chat || value.runId !== turn || !Array.isArray(value.rows) ||
            value.rows.length < 1 || value.rows.length > 32)
          throw new Error("Invalid AG-UI journal page.");
        const page: ChatEvent[] = [];
        for (const raw of value.rows) {
          const row = record(raw);
          if (!row || row.turn_id !== turn || !Number.isSafeInteger(row.seq) || row.seq !== cursor + 1 ||
              typeof row.kind !== "string" || row.kind.length > 128 ||
              (row.text !== undefined && row.text !== null && typeof row.text !== "string") ||
              !record(row.data) || !Number.isSafeInteger(row.created_at_ms))
            throw new Error("AG-UI journal sequence or identity mismatch.");
          page.push(row as unknown as ChatEvent);
          cursor++;
        }
        batch.push(...page);
      }
      if (buffer.length > MAX_FRAME) throw new Error("AG-UI frame exceeds observation budget.");
      if (batch.length && !signal.aborted) publish(batch);
    }
  } finally {
    signal.removeEventListener("abort", abort);
    await reader.cancel().catch(() => {});
    reader.releaseLock();
  }
}
