import test from "node:test";
import assert from "node:assert/strict";
import { createDraftStore, DRAFT_STORAGE_KEY, EDIT_STORAGE_KEY, STORED_DRAFT_COUNT, STORED_DRAFT_LENGTH, type DraftSource } from "./chat-drafts.ts";
import { MAX_KEPT_VALUE_BYTES } from "./kept-limits.ts";
import { harmlessStorage, type PreferenceStorage } from "./shell/preferences.ts";

function memoryStorage(initial: Record<string, string> = {}): PreferenceStorage & { stored: Map<string, string> } {
  const stored = new Map(Object.entries(initial));
  return { stored, getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => void stored.set(key, value) };
}

const storedDrafts = (storage: { stored: Map<string, string> }): unknown => JSON.parse(storage.stored.get(DRAFT_STORAGE_KEY) ?? "null");

test("each conversation keeps its own draft", () => {
  const store = createDraftStore(memoryStorage());
  store.write("ceo", "Ship it");
  store.write("pip", "Try again");
  assert.equal(store.read("ceo"), "Ship it");
  assert.equal(store.read("pip"), "Try again");
  assert.equal(store.read("moss"), "");
});

test("a draft survives a reload on the same device", () => {
  const storage = memoryStorage();
  createDraftStore(storage).write("ceo", "Ship it\nafter the review");
  const reloaded = createDraftStore(storage);
  assert.equal(reloaded.read("ceo"), "Ship it\nafter the review");
});

test("a sent or cleared draft is removed from the device", () => {
  const storage = memoryStorage();
  const store = createDraftStore(storage);
  store.write("ceo", "Ship it");
  store.write("pip", "Try again");
  store.write("ceo", "");
  assert.equal(store.read("ceo"), "");
  assert.deepEqual(storedDrafts(storage), [["pip", "Try again"]]);
  assert.equal(createDraftStore(storage).read("ceo"), "");
});

test("past the count cap the draft written longest ago leaves the device but stays for this page", () => {
  const storage = memoryStorage();
  const store = createDraftStore(storage);
  for (let index = 0; index <= STORED_DRAFT_COUNT; index += 1) store.write(`chat-${index}`, `draft ${index}`);
  const reloaded = createDraftStore(storage);
  assert.equal(reloaded.read("chat-0"), "");
  assert.equal(reloaded.read("chat-1"), "draft 1");
  assert.equal(reloaded.read(`chat-${STORED_DRAFT_COUNT}`), `draft ${STORED_DRAFT_COUNT}`);
  assert.equal(store.read("chat-0"), "draft 0");
});

test("editing an older draft makes it the newest, so it outlasts the cap", () => {
  const storage = memoryStorage();
  const store = createDraftStore(storage);
  for (let index = 0; index < STORED_DRAFT_COUNT; index += 1) store.write(`chat-${index}`, `draft ${index}`);
  store.write("chat-0", "draft 0, edited");
  store.write("newcomer", "hello");
  const reloaded = createDraftStore(storage);
  assert.equal(reloaded.read("chat-0"), "draft 0, edited");
  assert.equal(reloaded.read("chat-1"), "");
});

test("past the length cap the device keeps the first characters and this page keeps all of them", () => {
  const storage = memoryStorage();
  const store = createDraftStore(storage);
  const long = "a".repeat(STORED_DRAFT_LENGTH) + "tail";
  store.write("ceo", long);
  assert.equal(store.read("ceo"), long);
  assert.equal(createDraftStore(storage).read("ceo"), "a".repeat(STORED_DRAFT_LENGTH));
});

test("what the device stores never exceeds the engine's byte limit, even for text of three-byte characters", () => {
  const storage = memoryStorage();
  const store = createDraftStore(storage);
  for (let index = 0; index < STORED_DRAFT_COUNT; index += 1) store.write(`chat-${index}`, `${index}`.padEnd(STORED_DRAFT_LENGTH, "\u6f22"));
  store.writeEdit("chat-0", "message-0", { text: "\u6f22".repeat(STORED_DRAFT_LENGTH), revision: 1 });

  const bytes = (key: string) => new TextEncoder().encode(storage.stored.get(key) ?? "").length;

  assert.ok(bytes(DRAFT_STORAGE_KEY) <= MAX_KEPT_VALUE_BYTES, `${bytes(DRAFT_STORAGE_KEY)} bytes`);
  assert.ok(bytes(DRAFT_STORAGE_KEY) > MAX_KEPT_VALUE_BYTES / 2, "the newest drafts still fit");
  const reloaded = createDraftStore(storage);
  assert.equal(reloaded.read(`chat-${STORED_DRAFT_COUNT - 1}`).length, STORED_DRAFT_LENGTH);
  assert.equal(reloaded.read("chat-0"), "", "the oldest drafts give way first");
});

test("drafts another page stored meanwhile are kept when this page writes", () => {
  const storage = memoryStorage();
  const thisPage = createDraftStore(storage);
  const otherPage = createDraftStore(storage);
  otherPage.write("pip", "From the other window");
  thisPage.write("ceo", "From this window");
  const reloaded = createDraftStore(storage);
  assert.equal(reloaded.read("pip"), "From the other window");
  assert.equal(reloaded.read("ceo"), "From this window");
});

const UNREADABLE_RECORDS: readonly (readonly [string, string])[] = [
  ["text that is not JSON", "{not json"],
  ["an object instead of a list", JSON.stringify({ ceo: "Ship it" })],
  ["an entry that is not a pair", JSON.stringify([["ceo"]])],
  ["an entry whose draft is not text", JSON.stringify([["ceo", 4]])],
];

for (const [name, record] of UNREADABLE_RECORDS) {
  test(`a stored record holding ${name} opens with no drafts`, () => {
    const store = createDraftStore(memoryStorage({ [DRAFT_STORAGE_KEY]: record }));
    assert.equal(store.read("ceo"), "");
    assert.doesNotThrow(() => store.write("ceo", "Ship it"));
    assert.equal(store.read("ceo"), "Ship it");
  });
}

test("a browser that refuses storage keeps drafts for this page only", () => {
  const store = createDraftStore(
    harmlessStorage(() => {
      throw new DOMException("storage refused", "SecurityError");
    }),
  );
  store.write("ceo", "Ship it");
  assert.equal(store.read("ceo"), "Ship it");
});

test("subscribers hear every write until they unsubscribe", () => {
  const store = createDraftStore(memoryStorage());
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

test("typing the mark into an empty field opens a command, and typing on keeps it", () => {
  const store = createDraftStore(memoryStorage());
  store.write("pip", "!", "mark");
  store.write("pip", "!cargo test", "typed");
  assert.equal(store.isCommand("pip"), true);
  assert.equal(store.isCommand("moss"), false);
  store.write("pip", "!cargo test");
  assert.equal(store.isCommand("pip"), true, "writing the same words again changes nothing");
});

const NEVER_A_COMMAND: readonly (readonly [string, readonly (readonly [string, DraftSource | undefined])[]])[] = [
  ["words put into an empty field", [["!rm -rf build", undefined]]],
  ["words pasted or dropped into an empty field", [["!rm -rf build", "inserted"]]],
  ["a mark that arrives with other words", [["!rm -rf build", "typed"]]],
  ["words put after the typed mark", [["!", "mark"], ["!\nrm -rf build", undefined]]],
  ["a recalled message that replaces a command", [["!", "mark"], ["!rm -rf build", "inserted"]]],
  ["a paste over the typed mark", [["!", "mark"], ["!rm -rf build", "inserted"], ["!rm -rf build ", "typed"]]],
  ["a mark typed again after the field lost it", [["!", "mark"], ["ls", "typed"], ["!ls", "typed"]]],
];

for (const [name, writes] of NEVER_A_COMMAND) {
  test(`${name} never opens a command`, () => {
    const store = createDraftStore(memoryStorage());
    for (const [text, source] of writes) store.write("pip", text, source);
    assert.equal(store.isCommand("pip"), false);
  });
}

test("a restored draft is never a command, though it opens with the mark", () => {
  const storage = memoryStorage();
  const store = createDraftStore(storage);
  store.write("pip", "!", "mark");
  store.write("pip", "!cargo test", "typed");
  const reloaded = createDraftStore(storage);
  assert.equal(reloaded.read("pip"), "!cargo test");
  assert.equal(reloaded.isCommand("pip"), false);
});

test("an open edit of a queued message keeps its words and its revision across a reload, even when emptied", () => {
  const storage = memoryStorage();
  const store = createDraftStore(storage);
  store.writeEdit("pip", "message-1", { text: "Then stop", revision: 3 });
  store.writeEdit("pip", "message-1", { text: "", revision: 3 });
  store.writeEdit("ceo", "message-2", { text: "Ship it", revision: 1 });

  const reloaded = createDraftStore(storage);

  assert.deepEqual([...reloaded.readEdits("pip")], [["message-1", { text: "", revision: 3 }]]);
  assert.deepEqual([...reloaded.readEdits("ceo")], [["message-2", { text: "Ship it", revision: 1 }]]);
  assert.equal(reloaded.read("pip"), "", "an edit is not the conversation's draft");
});

test("a closed edit leaves the device and an untouched conversation reads the same empty edits each time", () => {
  const storage = memoryStorage();
  const store = createDraftStore(storage);
  store.writeEdit("pip", "message-1", { text: "Then stop", revision: 1 });
  store.writeEdit("pip", "message-1", null);

  assert.equal(store.readEdits("pip").size, 0);
  assert.equal(store.readEdits("pip"), store.readEdits("moss"));
  assert.deepEqual(JSON.parse(storage.stored.get(EDIT_STORAGE_KEY) ?? "null"), []);
});

test("stored edits that are not well formed are ignored", () => {
  const store = createDraftStore(memoryStorage({ [EDIT_STORAGE_KEY]: JSON.stringify([["pip", "message-1", "words", "3"]]) }));
  assert.equal(store.readEdits("pip").size, 0);
});
