import { nextTurnRead, readTurnBatch } from "./turn-observation.ts";

type Row = { seq: number; turn_id: string };
type Stage = { state: string; updated_at_ms: number };
export type TurnSnapshot<T> = { events: readonly T[]; error: string; isComplete: boolean };
type Reader<T> = (cursor: number, signal: AbortSignal) => Promise<T[]>;
type Listener<T> = (snapshot: TurnSnapshot<T>) => void;
type StreamReader<T> = (cursor: number, signal: AbortSignal, publish: (rows: T[]) => void) => Promise<void>;
const activeStage = (stage: string) => ["queued", "running", "cancelling"].includes(stage);
type Entry<T> = {
  turnId: string; stage: Stage; reader: Reader<T>; controller: AbortController;
  cursor: number; snapshot: TurnSnapshot<T>; listeners: Set<Listener<T>>;
  timer?: ReturnType<typeof setTimeout>; reading: boolean;
  stream?: StreamReader<T>; attemptedStream: boolean;
};

/** One observation per controller-client/chat/turn, with no persistent
 * unbounded cache. The last unsubscriber cancels only reads, never a job. */
export class TurnObservationPool<T extends Row> {
  private entries = new Map<string, Entry<T>>();
  subscribe(key: string, turnId: string, stage: Stage, reader: Reader<T>, listener: Listener<T>, stream?: StreamReader<T>): () => void {
    let entry = this.entries.get(key);
    const created = !entry;
    if (!entry) {
      entry = {turnId, stage, reader, controller:new AbortController(), cursor:0,
        snapshot:{events:[],error:"",isComplete:false}, listeners:new Set(), reading:false, stream, attemptedStream:false};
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
    if (!activeStage(entry.stage.state) && activeStage(stage.state)) entry.attemptedStream = false;
    entry.stage = stage;
    if (changed && entry.snapshot.isComplete) this.publish(entry, {...entry.snapshot, isComplete:false});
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
    if (entry.stream && activeStage(entry.stage.state) && !entry.attemptedStream) {
      entry.attemptedStream = true;
      void this.drainStream(entry, entry.stream);
    } else void this.drain(entry);
  }

  private async drainStream(entry: Entry<T>, stream: StreamReader<T>) {
    const start = entry.cursor;
    try {
      await stream(entry.cursor, entry.controller.signal, rows => {
        if (entry.controller.signal.aborted || !rows.length) return;
        let cursor = entry.cursor;
        for (const row of rows) {
          if (row.turn_id !== entry.turnId || !Number.isSafeInteger(row.seq) || row.seq !== cursor + 1)
            throw new Error("AG-UI journal sequence mismatch.");
          cursor++;
        }
        entry.cursor = cursor;
        this.publish(entry,{events:[...entry.snapshot.events,...rows],error:"",isComplete:false});
      });
    } catch {
      // A stream that delivered rows reconnects after the last one; any
      // other ending falls back to the authenticated journal reader at the
      // last committed sequence. Neither replays a prompt.
    } finally {
      entry.reading = false;
      if (entry.cursor > start && activeStage(entry.stage.state)) entry.attemptedStream = false;
      if (!entry.controller.signal.aborted && entry.listeners.size)
        entry.timer = setTimeout(() => this.read(entry),0);
    }
  }

  private async drain(entry: Entry<T>) {
    const stateAtRead = entry.stage.state;
    let delay: number | null = null;
    try {
      const batch = await readTurnBatch(entry.turnId, entry.cursor, after => entry.reader(after, entry.controller.signal));
      if (entry.controller.signal.aborted) return;
      entry.cursor = batch.cursor;
      delay = nextTurnRead(stateAtRead,entry.stage.state,batch.caughtUp,true);
      const isComplete = batch.caughtUp && stateAtRead === entry.stage.state && !activeStage(stateAtRead);
      if (batch.events.length || entry.snapshot.error || entry.snapshot.isComplete !== isComplete) {
        const events = batch.events.length ? [...entry.snapshot.events,...batch.events] : entry.snapshot.events;
        this.publish(entry,{events,error:"",isComplete});
      }
    } catch (error) {
      delay = nextTurnRead(stateAtRead,entry.stage.state,false,false);
      if (!entry.controller.signal.aborted) this.publish(entry,{events:entry.snapshot.events,error:error instanceof Error ? error.message : String(error),isComplete:false});
    } finally {
      entry.reading = false;
      if (!entry.controller.signal.aborted && entry.listeners.size && delay !== null) {
        entry.timer = setTimeout(() => this.read(entry),delay);
      }
    }
  }
}
