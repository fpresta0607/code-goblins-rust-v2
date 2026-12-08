import test from "node:test";
import assert from "node:assert/strict";
import {providerKey,providerNames} from "./design-system/provider-identity.ts";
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
