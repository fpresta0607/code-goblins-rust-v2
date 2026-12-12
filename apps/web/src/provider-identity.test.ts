import test from "node:test";
import assert from "node:assert/strict";
import {existsSync,readFileSync} from "node:fs";
import {agentKey,agentName,providerKey,providerNames} from "./design-system/provider-identity.ts";
test("brand marks use exact known identities, not fuzzy guesses",()=>{
  assert.equal(providerNames.length,36);
  assert.equal(providerKey("Claude Code"),"anthropic");
  assert.equal(providerKey("claude_code"),"anthropic");
  assert.equal(providerKey("Codex"),"openai");
  assert.equal(providerKey("GitHub"),"github");
  assert.equal(providerKey("unknown-github-proxy"),undefined);
  assert.equal(providerKey("__proto__"),undefined);
  assert.equal(providerKey(""),undefined);
});

const agentArt=(id:string)=>new URL(`./design-system/art/agents/${agentKey(id)}.svg`,import.meta.url);
test("every way the app names an agent reaches that agent's own mark",()=>{
  for(const [id,key] of [["claude","claude-acp"],["claude-code","claude-acp"],["claude_code","claude-acp"],["claude-acp","claude-acp"],["codex","codex-acp"],["pi","pi-acp"],["gemini","gemini"],["__proto__","__proto__"]]){
    assert.equal(agentKey(id),key,id);
  }
  const seeded=JSON.parse(readFileSync(new URL("../../../crates/goblins-core/agents/registry-seed.json",import.meta.url),"utf8")).agents.map((agent:{id:string})=>agent.id);
  for(const id of [...seeded,"claude","claude-code","codex","pi","github-copilot-cli","cursor","qwen-code","opencode-v2"]) assert.ok(existsSync(agentArt(id)),id);
});
test("Claude Code and Pi are named as their owner names them",()=>{
  assert.equal(agentName("claude-acp","Claude Agent"),"Claude Code");
  assert.equal(agentName("pi-acp","pi ACP"),"Pi");
  assert.equal(agentName("codex-acp","Codex"),"Codex");
  assert.equal(agentName("constructor","Builder"),"Builder");
});
