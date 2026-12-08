import test from "node:test";
import assert from "node:assert/strict";
import { createDraftStore } from "./chat-drafts.ts";

test("each conversation keeps its own draft", () => {
  const store = createDraftStore();
  store.write("ceo", "Ship it");
  store.write("pip", "Try again");
  assert.equal(store.read("ceo"), "Ship it");
  assert.equal(store.read("pip"), "Try again");
  assert.equal(store.read("moss"), "");
});

test("clearing a draft removes it", () => {
  const store = createDraftStore();
  store.write("ceo", "Ship it");
  store.write("ceo", "");
  assert.equal(store.read("ceo"), "");
});

test("subscribers hear every write until they unsubscribe", () => {
  const store = createDraftStore();
  let calls = 0;
  const unsubscribe = store.subscribe(() => {
    calls += 1;
  });
  store.write("ceo", "a");
  store.write("ceo", "ab");
  unsubscribe();
  store.write("ceo", "abc");
  assert.equal(calls, 2);
});
