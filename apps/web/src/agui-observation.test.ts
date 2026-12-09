import test from "node:test";
import assert from "node:assert/strict";
import { consumeJournalSse } from "./agui-observation.ts";
const started={type:"RUN_STARTED",threadId:"c",runId:"t"};
const ready=(after:number)=>({type:"CUSTOM",name:"goblins.journal_ready",value:{version:1,threadId:"c",runId:"t",after}});
const row=(seq:number)=>({seq,turn_id:"t",kind:"text_delta",text:"Hello 🟢",data:{},created_at_ms:1});
const page=(rows:unknown[])=>({type:"CUSTOM",name:"goblins.journal_page",value:{threadId:"c",runId:"t",rows}});
function input(frames:unknown[],chunk=11) {
  const bytes=new TextEncoder().encode(frames.map(frame=>"data: "+JSON.stringify(frame)+"\r\n\r\n").join(""));
  return new ReadableStream<Uint8Array>({start(controller){
    for(let i=0;i<bytes.length;i+=chunk)controller.enqueue(bytes.slice(i,i+chunk));
    controller.close();
  }});
}
test("fragmented UTF-8 and SSE frames preserve journal identity and resume cursor",async()=>{
  const received:unknown[]=[];
  await consumeJournalSse(input([started,ready(2),page([row(3),row(4)]),{type:"RUN_FINISHED",threadId:"c",runId:"t"}]),
    "c","t",2,new AbortController().signal,rows=>received.push(...rows));
  assert.deepEqual(received,[row(3),row(4)]);
});
test("unsupported server, wrong run, missing sequence and partial frames cannot commit rows",async()=>{
  for(const frames of [
    [started,{type:"MESSAGES_SNAPSHOT",messages:[]}],
    [{...started,runId:"other"},ready(0)],
    [started,ready(0),page([row(2)])],
    [started,ready(0),page([row(1),{...row(2),turn_id:"other"}])],
  ]){
    let count=0;
    await assert.rejects(consumeJournalSse(input(frames),"c","t",0,new AbortController().signal,rows=>{count+=rows.length;}));
    assert.equal(count,0);
  }
});
test("aborted observation never publishes buffered rows",async()=>{
  const controller=new AbortController();controller.abort();
  let count=0;
  await consumeJournalSse(input([started,ready(0),page([row(1)])]),"c","t",0,controller.signal,rows=>{count+=rows.length;});
  assert.equal(count,0);
});
