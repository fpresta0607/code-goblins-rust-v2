import test from "node:test";
import assert from "node:assert/strict";
import { TurnObservationPool, type TurnSnapshot } from "./shared-turn-observation.ts";

type Row = {turn_id:string;seq:number};
const turn = "turn-1", key = "chat/turn-1";
const stage = {state:"completed",updated_at_ms:1};
const tick = () => new Promise(resolve => setTimeout(resolve,0));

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
