import test from "node:test";
import assert from "node:assert/strict";
import { nextTurnRead, readTurnBatch, TURN_EVENT_PAGE, TURN_BATCH_PAGES } from "./turn-observation.ts";

const turn = "turn-1";
const page = (after: number, count = TURN_EVENT_PAGE) =>
  Array.from({ length: count }, (_, i) => ({ seq: after + i + 1, turn_id: turn }));

test("failed second page does not commit a partially read batch", async () => {
  const observed: number[] = [];
  let cursor = 0;
  const read = async (after: number) => {
    observed.push(after);
    if (after === TURN_EVENT_PAGE) throw new Error("connection interrupted");
    return page(after);
  };
  await assert.rejects(async () => {
    cursor = (await readTurnBatch(turn, cursor, read)).cursor;
  }, /connection interrupted/);
  assert.equal(cursor, 0);
  assert.deepEqual(observed, [0, TURN_EVENT_PAGE]);
  const retry = await readTurnBatch(turn, cursor, async (after) =>
    page(after, after === 0 ? TURN_EVENT_PAGE : 2));
  assert.equal(retry.cursor, TURN_EVENT_PAGE + 2);
  assert.equal(retry.events.length, TURN_EVENT_PAGE + 2);
  assert.equal(retry.caughtUp, true);
});

test("bounded full batches preserve the next cursor and require a continuation", async () => {
  const batch = await readTurnBatch(turn, 0, async after => page(after));
  assert.equal(batch.cursor, TURN_BATCH_PAGES * TURN_EVENT_PAGE);
  assert.equal(batch.caughtUp, false);
  const remaining = await readTurnBatch(turn, batch.cursor, async () => []);
  assert.equal(remaining.caughtUp, true);
  assert.equal(remaining.cursor, batch.cursor);
});

test("invalid or foreign journal rows cannot advance the cursor", async () => {
  await assert.rejects(readTurnBatch(turn, 0, async () => [{seq: 2, turn_id: turn}]), /sequence mismatch/);
  await assert.rejects(readTurnBatch(turn, 0, async () => [{seq: 1, turn_id: "different"}]), /identity/);
  await assert.rejects(readTurnBatch(turn, 0, async () => page(0, TURN_EVENT_PAGE + 1)), /page exceeds/);
});

test("only a successful drained stable terminal read stops observation", () => {
  for (const state of ["completed", "cancelled", "failed"]) {
    assert.equal(nextTurnRead(state, state, true, true), null);
    assert.equal(nextTurnRead("running", state, true, true), 25);
    assert.equal(nextTurnRead(state, state, false, true), 25);
    assert.equal(nextTurnRead(state, state, true, false), 5000);
  }
  assert.equal(nextTurnRead("running", "running", true, true), 800);
  assert.equal(nextTurnRead("uncertain", "uncertain", true, true), 5000);
});
