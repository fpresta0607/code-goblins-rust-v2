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
  test(`a ${name} from storage means the value is simply not remembered`, () => {
    const storage = harmlessStorage(() => refusing(name));
    assert.equal(storage.getItem("goblins-tour"), null);
    assert.doesNotThrow(() => storage.setItem("goblins-tour", "offered"));
  });
}

test("storage that cannot even be opened reads as empty and drops writes", () => {
  const storage = harmlessStorage(() => {
    throw new DOMException("access denied", "SecurityError");
  });
  assert.equal(storage.getItem("goblins-tiles"), null);
  assert.doesNotThrow(() => storage.setItem("goblins-tiles", "{}"));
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
