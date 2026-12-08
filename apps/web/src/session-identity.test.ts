import test from "node:test";
import assert from "node:assert/strict";
import { homeCrew, roleForChat, sessionActivity, projectForChat } from "./session-identity.ts";
import type { Chat } from "./workspace-api";

const chat: Chat = { id:"same",title:"CEO Reviewer Builder",kind:"codex",cwd:"/project",created_at_ms:0,updated_at_ms:0,turns:[] };
const task = (kind: string) => ({steps:[{kind,chat_id:chat.id}]});
test("roles use actual bindings and stage identities, not model or title", () => {
  assert.equal(roleForChat(chat.id,null,[]),"neutral");
  assert.equal(roleForChat(chat.id,{chat_id:chat.id,project_id:"p"},[task("review")]),"ceo");
  assert.equal(roleForChat(chat.id,null,[task("implement"),task("repair")]),"builder");
  assert.equal(roleForChat(chat.id,null,[task("review"),task("implement")]),"neutral");
});
test("scope must be exact and unambiguous", () => {
  const project = {id:"p",name:"P",cwd:"/project",created_at_ms:0};
  assert.equal(projectForChat(chat,[project]),project);
  assert.equal(projectForChat(chat,[project,{...project,id:"q"}]),undefined);
  assert.equal(projectForChat(chat,[{...project,cwd:"/"}]),undefined);
});
test("stale observations never masquerade as active or verified", () => {
  const running: Chat = {...chat,turns:[{id:"t",session_id:"s",state:"running",text:"",created_at_ms:0,updated_at_ms:0}]};
  assert.equal(sessionActivity(running,false),"Unavailable");
  assert.equal(sessionActivity(running,true),"Working");
  assert.equal(sessionActivity({...running,turns:[{...running.turns[0],state:"completed"}]},true),"Idle");
});

test("Home contains actual working Goblins, not a permanent or inferred roster",()=>{
  const p={id:"p",name:"Project",cwd:"/project",created_at_ms:0};
  const ceo={chat_id:"ceo",project_id:"p"};
  const running={id:"t",session_id:"s",state:"running",text:"",created_at_ms:0,updated_at_ms:0};
  const worker:Chat={...chat,id:"worker",title:null,turns:[running]};
  const idle:Chat={...chat,id:"idle"};
  const coordinator:Chat={...chat,id:"ceo",turns:[running]};
  const foreign:Chat={...chat,id:"foreign",cwd:"/other",title:"Other goal",turns:[{...running,state:"uncertain"}]};
  const tasks=[{title:"Actual implementation goal",steps:[{id:"step",kind:"implement",state:"running",chat_id:"worker"}]}];
  const crew=homeCrew([worker,idle,coordinator,foreign],[p],ceo,tasks,true);
  assert.deepEqual(crew.map(row=>row.chat.id),["foreign","worker"]);
  assert.equal(crew[0].scope,undefined);
  assert.equal(crew[1].scope,p);
  assert.equal(crew[1].role,"builder");
  assert.equal(crew[1].title,"Actual implementation goal");
  assert.equal(crew[1].activity,"Working");
  assert.ok(homeCrew([worker,foreign],[p],ceo,tasks,false).every(row=>row.activity==="Unavailable"));
  assert.equal(homeCrew([idle,coordinator],[p],ceo,tasks,true).length,0);
});
