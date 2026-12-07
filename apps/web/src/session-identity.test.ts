import test from "node:test";
import assert from "node:assert/strict";
import { roleForChat, sessionActivity, projectForChat } from "./session-identity.ts";
import type { Chat, TaskRecord } from "./workspace-api";

const chat: Chat = { id:"same",title:"CEO Reviewer Builder",kind:"codex",cwd:"/project",created_at_ms:0,updated_at_ms:0,turns:[] };
const task = (kind: string) => ({steps:[{kind,chat_id:chat.id}]} as TaskRecord);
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
