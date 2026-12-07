import test from "node:test";
import assert from "node:assert/strict";
import { encodeSpeechWav } from "./speech-audio.ts";

test("speech WAV is exact mono 16kHz PCM with clamped samples",()=>{
  const bytes=encodeSpeechWav(new Float32Array([-2,-1,0,1,2,NaN]));
  const view=new DataView(bytes);
  assert.equal(bytes.byteLength,56);
  assert.equal(view.getUint32(4,true),48);
  assert.equal(view.getUint16(22,true),1);
  assert.equal(view.getUint32(24,true),16000);
  assert.equal(view.getUint16(34,true),16);
  assert.deepEqual(Array.from({length:6},(_,i)=>view.getInt16(44+i*2,true)),[-32768,-32768,0,32767,32767,0]);
  assert.throws(()=>encodeSpeechWav(new Float32Array(0)));
  assert.throws(()=>encodeSpeechWav(new Float32Array(960001)));
});
