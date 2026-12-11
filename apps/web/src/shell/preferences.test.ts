import test from "node:test";
import assert from "node:assert/strict";
import { harmlessStorage } from "./preferences.ts";

const refusing = (name: string) => ({
  getItem: (): string | null => {
    throw new DOMException("storage refused", name);
  },
  setItem: (): void => {
    throw new DOMException("storage refused", name);
  },
});

for (const name of ["QuotaExceededError", "SecurityError"]) {
  test(`a ${name} from storage keeps the value for this page only`, () => {
    const storage = harmlessStorage(() => refusing(name));
    assert.equal(storage.getItem("goblins-tour"), null);
    assert.doesNotThrow(() => storage.setItem("goblins-tour", "offered"));
    assert.equal(storage.getItem("goblins-tour"), "offered");
    assert.equal(harmlessStorage(() => refusing(name)).getItem("goblins-tour"), null);
  });
}

test("storage that cannot even be opened reads as empty and keeps writes in the page", () => {
  const storage = harmlessStorage(() => {
    throw new DOMException("access denied", "SecurityError");
  });
  assert.equal(storage.getItem("goblins-tiles"), null);
  assert.doesNotThrow(() => storage.setItem("goblins-tiles", "{}"));
  assert.equal(storage.getItem("goblins-tiles"), "{}");
});

test("a write that later succeeds takes over from the value kept in the page", () => {
  const stored = new Map<string, string>();
  let isFull = true;
  const storage = harmlessStorage(() => ({
    getItem: (key) => stored.get(key) ?? null,
    setItem: (key, value) => {
      if (isFull) throw new DOMException("full", "QuotaExceededError");
      stored.set(key, value);
    },
  }));
  storage.setItem("goblins-send-key", "ctrl-enter");
  isFull = false;
  storage.setItem("goblins-send-key", "enter");
  stored.set("goblins-send-key", "ctrl-enter");
  assert.equal(storage.getItem("goblins-send-key"), "ctrl-enter");
});

test("working storage reads back what was written", () => {
  const stored = new Map<string, string>();
  const storage = harmlessStorage(() => ({ getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => void stored.set(key, value) }));
  storage.setItem("goblins-tour", "offered");
  assert.equal(storage.getItem("goblins-tour"), "offered");
});

test("a fault that is not the browser refusing storage still surfaces", () => {
  const storage = harmlessStorage(() => {
    throw new TypeError("a bug");
  });
  assert.throws(() => storage.getItem("goblins-tour"), TypeError);
  assert.throws(() => storage.setItem("goblins-tour", "offered"), TypeError);
});
