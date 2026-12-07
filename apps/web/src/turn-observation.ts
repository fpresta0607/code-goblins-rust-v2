/** Read-only journal observation. A batch is committed to the caller only
 * after every page succeeds. Retrying a lost response cannot skip events. */
export const TURN_EVENT_PAGE = 500;
export const TURN_BATCH_PAGES = 8;

type Sequenced = { seq: number; turn_id: string };

export async function readTurnBatch<T extends Sequenced>(
  turnId: string,
  after: number,
  readPage: (cursor: number) => Promise<T[]>,
): Promise<{ events: T[]; cursor: number; caughtUp: boolean }> {
  let cursor = after;
  const events: T[] = [];
  for (let page = 0; page < TURN_BATCH_PAGES; page++) {
    const rows = await readPage(cursor);
    if (rows.length > TURN_EVENT_PAGE) {
      throw new Error("Turn journal page exceeds its expected limit.");
    }
    for (const row of rows) {
      if (row.turn_id !== turnId || !Number.isSafeInteger(row.seq) || row.seq !== cursor + 1) {
        throw new Error("Turn journal identity or sequence mismatch. Retrying from last confirmed event.");
      }
      events.push(row);
      cursor = row.seq;
    }
    if (rows.length < TURN_EVENT_PAGE) {
      return { events, cursor, caughtUp: true };
    }
  }
  return { events, cursor, caughtUp: false };
}

/** A stable settled controller state plus a drained journal is sufficient
 * to stop observation. Uncertain is deliberately not a settled outcome. */
export function nextTurnRead(
  stateAtRead: string,
  currentState: string,
  caughtUp: boolean,
  succeeded: boolean,
): number | null {
  if (!succeeded) return 5000;
  if (!caughtUp) return 25;
  if (stateAtRead === currentState &&
      ["completed", "failed", "cancelled"].includes(currentState)) return null;
  if (stateAtRead !== currentState) return 25;
  return ["queued", "running", "cancelling"].includes(currentState) ? 800 : 5000;
}
