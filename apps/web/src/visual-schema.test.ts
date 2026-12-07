import assert from "node:assert/strict";
import test from "node:test";
import {annotationTargets, parseWidget, visualParts, visualInstruction, MAX_WIDGET_BYTES} from "./visual-schema.ts";
const metric = {version:1,kind:"metrics",title:"Build",items:[{label:"Tests",value:"203"}]};
const fence = (v:unknown) => "\x60\x60\x60goblin-ui\n"+JSON.stringify(v)+"\n\x60\x60\x60";
test("valid schemas preserve data, enforce closed fields and supported versions",()=>{
  assert.deepEqual(parseWidget(JSON.stringify(metric)),metric);
  assert.throws(()=>parseWidget(JSON.stringify({...metric,action:"shell"})));
  assert.throws(()=>parseWidget(JSON.stringify({...metric,version:2})));
  assert.throws(()=>parseWidget(JSON.stringify({...metric,items:[{label:"a",value:"b",url:"https://example.org"}]})));
  assert.throws(()=>parseWidget(" ".repeat(MAX_WIDGET_BYTES+1)));
});
test("diagram references and chart numbers are validated",()=>{
  const diagram={version:1,kind:"diagram",title:"Map",nodes:[{id:"a",label:"Client",x:0,y:0},{id:"b",label:"Rust",x:100,y:100}],edges:[{from:"a",to:"b"}]};
  assert.deepEqual(parseWidget(JSON.stringify(diagram)),diagram);
  assert.throws(()=>parseWidget(JSON.stringify({...diagram,edges:[{from:"a",to:"missing"}]})));
  assert.throws(()=>parseWidget(JSON.stringify({...diagram,nodes:[diagram.nodes[0],diagram.nodes[0]]})));
  assert.throws(()=>parseWidget('{"version":1,"kind":"bar","title":"Bad","unit":"s","items":[{"label":"A","value":1e309}]}'));
});
test("streaming widgets stay inert until closed; code examples remain code",()=>{
  const open=fence(metric).slice(0,-3);
  assert.equal(visualParts(open,true).at(-1)?.kind,"pending");
  assert.equal(visualParts(open,false).at(-1)?.kind,"invalid");
  assert.deepEqual(visualParts("Intro\n"+fence(metric)+"\nAfter",true).map(p=>p.kind),["markdown","widget","markdown"]);
  const example="\x60\x60\x60\x60md\n"+fence(metric)+"\n\x60\x60\x60\x60";
  assert.deepEqual(visualParts(example,false),[{kind:"markdown",text:example}]);
});
test("widget count is bounded and choice/drawing inputs are constrained",()=>{
  const widgets=visualParts(Array.from({length:10},()=>fence(metric)).join("\n"),false);
  assert.equal(widgets.filter(p=>p.kind==="widget").length,8);
  assert.equal(widgets.filter(p=>p.kind==="invalid").length,2);
  assert.throws(()=>parseWidget(JSON.stringify({version:1,kind:"choice",title:"Pick",options:["a","a"]})));
  assert.throws(()=>parseWidget(JSON.stringify({version:1,kind:"drawing",title:"Draw",strokes:[{tone:"javascript",points:[{x:1,y:2}]}]})));
  assert.match(visualInstruction("Draw my system"),/^Draw my system\n\n/);
});

test("annotations address immutable parts, graph nodes and chart items",()=>{
  const graph={version:1,kind:"diagram",title:"Architecture",nodes:[{id:"redis",label:"Redis",x:20,y:30},{id:"sqlite",label:"SQLite",x:70,y:30}],edges:[{from:"redis",to:"sqlite"}]};
  const parts=visualParts("Decision evidence\n"+fence(graph)+"\n"+fence(metric),false);
  assert.deepEqual(annotationTargets(parts[0],0),[{target:"part:0",label:"Text / code block 1"}]);
  assert.deepEqual(annotationTargets(parts[1],1).map(x=>x.target),["part:1","part:1:node:redis","part:1:node:sqlite","part:1:edge:0"]);
  assert.deepEqual(annotationTargets(parts[2],2).map(x=>x.target),["part:2","part:2:item:0"]);
  assert.deepEqual(annotationTargets({kind:"invalid",raw:"bad"},0),[]);
});

test("tables, diffs and image evidence reject unbounded or unsafe fields",()=>{
  const table={version:1,kind:"table",title:"Cost",columns:["Option","Price"],rows:[["Local","0"]]};
  const diff={version:1,kind:"diff",title:"Review",path:"src/app.ts",lines:[{tone:"add",text:"return 1;"}]};
  const img={version:1,kind:"image",title:"Screenshot",path:"assets/demo.png",sha256:"a".repeat(64)};
  assert.deepEqual(parseWidget(JSON.stringify(table)),table);
  assert.deepEqual(parseWidget(JSON.stringify(diff)),diff);
  assert.deepEqual(parseWidget(JSON.stringify(img)),img);
  assert.throws(()=>parseWidget(JSON.stringify({...table,rows:[["Local"]]})));
  assert.throws(()=>parseWidget(JSON.stringify({...img,path:"../demo.png"})));
  assert.throws(()=>parseWidget(JSON.stringify({...img,path:"https://example.com/a.png"})));
  assert.throws(()=>parseWidget(JSON.stringify({...img,sha256:"bad"})));
  assert.deepEqual(annotationTargets(visualParts(fence(table),false)[0],0).map(x=>x.target),["part:0","part:0:cell:0:0","part:0:cell:0:1"]);
  assert.deepEqual(annotationTargets(visualParts(fence(diff),false)[0],0).map(x=>x.target),["part:0","part:0:line:0"]);
});
