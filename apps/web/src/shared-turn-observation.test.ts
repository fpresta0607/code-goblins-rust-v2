import test from "node:test";
import assert from "node:assert/strict";
import { TurnObservationPool, type TurnSnapshot } from "./shared-turn-observation.ts";
import { TURN_BATCH_PAGES, TURN_EVENT_PAGE } from "./turn-observation.ts";

type Row = {turn_id:string;seq:number};
const turn = "turn-1", key = "chat/turn-1";
const stage = {state:"completed",updated_at_ms:1};
const tick = () => new Promise(resolve => setTimeout(resolve,0));

test("a settled turn completes only after the final page, even when that page is empty", { timeout: 5000 }, async () => {
  const pool = new TurnObservationPool<Row>();
  const count = TURN_BATCH_PAGES * TURN_EVENT_PAGE;
  const snapshots: [number, boolean][] = [];
  let finish!: () => void;
  const done = new Promise<void>((resolve) => { finish = resolve; });
  const off = pool.subscribe(key, turn, stage, async (cursor) => {
    if (cursor === count) return [];
    return Array.from({ length: TURN_EVENT_PAGE }, (_, index) => ({ turn_id: turn, seq: cursor + index + 1 }));
  }, (snapshot) => {
    snapshots.push([snapshot.events.length, snapshot.isComplete]);
    if (snapshot.isComplete) finish();
  });
  try {
    await done;
    assert.deepEqual(snapshots, [[0, false], [count, false], [count, true]]);
  } finally {
    off();
  }
});

test("two views share one read and one immutable observation snapshot", async () => {
  const pool = new TurnObservationPool<Row>();
  let calls = 0, signal:AbortSignal|undefined;
  let resolve!: (rows:Row[])=>void;
  const response = new Promise<Row[]>(done=>{resolve=done;});
  const reader = (_cursor:number,s:AbortSignal)=>{calls++;signal=s;return response;};
  let a:TurnSnapshot<Row>|undefined,b:TurnSnapshot<Row>|undefined;
  const offA = pool.subscribe(key,turn,stage,reader,s=>{a=s;});
  const offB = pool.subscribe(key,turn,stage,reader,s=>{b=s;});
  try {
    assert.equal(calls,1);
    offA();
    assert.equal(signal?.aborted,false);
    resolve([{turn_id:turn,seq:1}]);
    await tick();
    assert.equal(b?.events.length,1);
    assert.equal(a?.events.length,0);
    assert.equal(calls,1);
  } finally { offA();offB(); }
  assert.equal(signal?.aborted,true);
});

test("last close aborts an in-flight read, reopen starts from zero",async()=>{
  const pool = new TurnObservationPool<Row>();
  let firstSignal:AbortSignal|undefined;
  let finish!: (rows:Row[])=>void;
  const old = new Promise<Row[]>(done=>{finish=done;});
  let updates=0;
  const off=pool.subscribe(key,turn,stage,(_after,signal)=>{firstSignal=signal;return old;},()=>{updates++;});
  off();
  assert.equal(firstSignal?.aborted,true);
  finish([{turn_id:turn,seq:1}]);
  await tick();
  assert.equal(updates,1);
  let after=-1;
  const reopened=pool.subscribe(key,turn,stage,async cursor=>{after=cursor;return [];},()=>{});
  await tick();
  reopened();
  assert.equal(after,0);
});

test("a newer unsettled controller state restarts a drained observer",async()=>{
  const pool=new TurnObservationPool<Row>();
  let reads=0;
  const off=pool.subscribe(key,turn,stage,async()=>{reads++;return [];},()=>{});
  try {
    await tick();
    pool.update(key,{state:"running",updated_at_ms:0});
    await tick();
    assert.equal(reads,1);
    pool.update(key,{state:"uncertain",updated_at_ms:2});
    await tick();
    assert.equal(reads,2);
  } finally {off();}
});

test("one shared AG-UI stream falls back at its last committed sequence",async()=>{
  const pool=new TurnObservationPool<Row>();
  let streams=0,reads=0,after=-1;
  let end!:()=>void;
  const hold=new Promise<void>(resolve=>{end=resolve;});
  const active={state:"running",updated_at_ms:1};
  let latest:TurnSnapshot<Row>|undefined;
  const reader=async(cursor:number)=>{reads++;after=cursor;return [{turn_id:turn,seq:cursor+1}];};
  const stream=async(cursor:number,_signal:AbortSignal,publish:(rows:Row[])=>void)=>{
    streams++;assert.equal(cursor,0);publish([{turn_id:turn,seq:1}]);await hold;
    throw new Error("connection lost");
  };
  const a=pool.subscribe(key,turn,active,reader,()=>{},stream);
  const b=pool.subscribe(key,turn,active,reader,s=>{latest=s;},stream);
  try {
    assert.equal(streams,1);assert.equal(reads,0);
    assert.equal(latest?.events.length,1);
    a();pool.update(key,{state:"completed",updated_at_ms:2});end();
    await new Promise(resolve=>setTimeout(resolve,25));
    assert.equal(reads,1);assert.equal(after,1);
    assert.deepEqual(latest?.events.map(row=>row.seq),[1,2]);
  } finally {a();b();end();}
});
test("closing the last observer aborts streaming without a fallback read",async()=>{
  const pool=new TurnObservationPool<Row>();
  let observed:AbortSignal|undefined,reads=0;
  let end!:()=>void;
  const hold=new Promise<void>(resolve=>{end=resolve;});
  const off=pool.subscribe(key,turn,{state:"running",updated_at_ms:1},async()=>{reads++;return [];},()=>{},
    async(_after,signal)=>{observed=signal;await hold;});
  off();assert.equal(observed?.aborted,true);end();await tick();
  assert.equal(reads,0);
});
test("a stream that delivered rows reconnects after the last one before falling back",async()=>{
  const pool=new TurnObservationPool<Row>();
  const cursors:number[]=[];
  let reads=0,latest:TurnSnapshot<Row>|undefined;
  const stream=async(cursor:number,_signal:AbortSignal,publish:(rows:Row[])=>void)=>{
    cursors.push(cursor);
    if (cursor<2) publish([{turn_id:turn,seq:cursor+1}]);
  };
  const off=pool.subscribe(key,turn,{state:"running",updated_at_ms:1},async()=>{reads++;return [];},s=>{latest=s;},stream);
  try {
    for (let wait=0;wait<5;wait++) await tick();
    assert.deepEqual(cursors,[0,1,2],"each reconnect names the last delivered row");
    assert.deepEqual(latest?.events.map(row=>row.seq),[1,2]);
    assert.equal(reads,1,"a stream with nothing new falls back to the journal reader");
  } finally {off();}
});
