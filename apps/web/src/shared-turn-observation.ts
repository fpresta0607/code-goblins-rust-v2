import { nextTurnRead, readTurnBatch } from "./turn-observation.ts";

type Row = { seq: number; turn_id: string };
type Stage = { state: string; updated_at_ms: number };
export type TurnSnapshot<T> = { events: readonly T[]; error: string };
type Reader<T> = (cursor: number, signal: AbortSignal) => Promise<T[]>;
type Listener<T> = (snapshot: TurnSnapshot<T>) => void;
type Entry<T> = {
  turnId: string; stage: Stage; reader: Reader<T>; controller: AbortController;
  cursor: number; snapshot: TurnSnapshot<T>; listeners: Set<Listener<T>>;
  timer?: ReturnType<typeof setTimeout>; reading: boolean;
};

/** One observation per controller-client/chat/turn, with no persistent
 * unbounded cache. The last unsubscriber cancels only reads, never a job. */
export class TurnObservationPool<T extends Row> {
  private entries = new Map<string, Entry<T>>();
  subscribe(key: string, turnId: string, stage: Stage, reader: Reader<T>, listener: Listener<T>): () => void {
    let entry = this.entries.get(key);
    const created = !entry;
    if (!entry) {
      entry = {turnId, stage, reader, controller:new AbortController(), cursor:0,
        snapshot:{events:[],error:""}, listeners:new Set(), reading:false};
      this.entries.set(key,entry);
    }
    if (entry.turnId !== turnId) throw new Error("Turn observation identity mismatch");
    entry.listeners.add(listener);
    listener(entry.snapshot);
    this.update(key,stage);
    if (created) this.read(entry);
    const current = entry;
    return () => {
      current.listeners.delete(listener);
      if (!current.listeners.size && this.entries.get(key) === current) {
        current.controller.abort();
        clearTimeout(current.timer);
        this.entries.delete(key);
      }
    };
  }

  update(key: string, stage: Stage): void {
    const entry = this.entries.get(key);
    if (!entry || stage.updated_at_ms < entry.stage.updated_at_ms) return;
    const changed = stage.state !== entry.stage.state;
    entry.stage = stage;
    if (changed && !entry.reading) {
      clearTimeout(entry.timer);
      entry.timer = undefined;
      this.read(entry);
    }
  }

  private publish(entry: Entry<T>, snapshot: TurnSnapshot<T>) {
    entry.snapshot = snapshot;
    for (const listener of entry.listeners) listener(snapshot);
  }

  private read(entry: Entry<T>) {
    if (entry.reading || entry.controller.signal.aborted || !entry.listeners.size) return;
    entry.reading = true;
    entry.timer = undefined;
    void this.drain(entry);
  }

  private async drain(entry: Entry<T>) {
    const stateAtRead = entry.stage.state;
    let caughtUp = false, succeeded = false;
    try {
      const batch = await readTurnBatch(entry.turnId, entry.cursor, after => entry.reader(after, entry.controller.signal));
      if (entry.controller.signal.aborted) return;
      entry.cursor = batch.cursor;
      caughtUp = batch.caughtUp;
      succeeded = true;
      if (batch.events.length || entry.snapshot.error) {
        this.publish(entry,{events:[...entry.snapshot.events,...batch.events],error:""});
      }
    } catch (error) {
      if (!entry.controller.signal.aborted) this.publish(entry,{events:entry.snapshot.events,error:error instanceof Error ? error.message : String(error)});
    } finally {
      entry.reading = false;
      if (!entry.controller.signal.aborted && entry.listeners.size) {
        const delay = nextTurnRead(stateAtRead,entry.stage.state,caughtUp,succeeded);
        if (delay !== null) entry.timer = setTimeout(() => this.read(entry),delay);
      }
    }
  }
}
