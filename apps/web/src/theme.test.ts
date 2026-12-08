import test from "node:test";
import assert from "node:assert/strict";
import { THEME_STORAGE_KEY, applyTheme, persistTheme, readTheme } from "./theme.ts";

const storageWith = (value: string | null) => ({ getItem: (key: string) => (key === THEME_STORAGE_KEY ? value : null) });

test("readTheme defaults to night when nothing is stored", () => {
  assert.equal(readTheme(storageWith(null)), "night");
});

test("readTheme returns the stored light theme", () => {
  assert.equal(readTheme(storageWith("light")), "light");
});

test("readTheme falls back to night for an unknown stored value", () => {
  assert.equal(readTheme(storageWith("sepia")), "night");
});

test("applyTheme sets data-theme for light and removes it for night", () => {
  const attributes = new Map<string, string>();
  const root = {
    setAttribute: (name: string, value: string) => void attributes.set(name, value),
    removeAttribute: (name: string) => void attributes.delete(name),
  };

  applyTheme("light", root);
  assert.equal(attributes.get("data-theme"), "light");

  applyTheme("night", root);
  assert.equal(attributes.has("data-theme"), false);
});

test("persistTheme writes the choice under the theme storage key", () => {
  const written: Array<[string, string]> = [];

  persistTheme("light", { setItem: (key, value) => void written.push([key, value]) });

  assert.deepEqual(written, [[THEME_STORAGE_KEY, "light"]]);
});
