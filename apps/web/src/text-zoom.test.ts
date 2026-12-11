import test from "node:test";
import assert from "node:assert/strict";
import { TEXT_ZOOM_STORAGE_KEY, applyTextZoom, nearTextZoom, nextTextZoom, persistTextZoom, readTextZoom, stepTextZoom, subscribeTextZoom, textZoomName, type TextZoom } from "./text-zoom.ts";

const storageWith = (value: string | null) => ({ getItem: (key: string) => (key === TEXT_ZOOM_STORAGE_KEY ? value : null) });
const key = (pressed: string, held: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean }> = { ctrlKey: true }) => ({ key: pressed, ctrlKey: false, metaKey: false, altKey: false, ...held });

function fakeRoot() {
  const attributes = new Map<string, string>();
  return {
    attributes,
    setAttribute: (name: string, value: string) => void attributes.set(name, value),
    removeAttribute: (name: string) => void attributes.delete(name),
  };
}

function fakeStorage(initial: string | null = null) {
  const values = new Map<string, string>(initial === null ? [] : [[TEXT_ZOOM_STORAGE_KEY, initial]]);
  return { values, getItem: (name: string) => values.get(name) ?? null, setItem: (name: string, value: string) => void values.set(name, value) };
}

const READ_CASES: readonly (readonly [string | null, TextZoom])[] = [
  [null, 0],
  ["-1", -1],
  ["1", 1],
  ["2", 2],
  ["3", 0],
  ["-2", 0],
  ["large", 0],
  ["", 0],
];

for (const [stored, expected] of READ_CASES) {
  test(`readTextZoom reads ${JSON.stringify(stored)} as step ${expected}`, () => {
    assert.equal(readTextZoom(storageWith(stored)), expected);
  });
}

const KEY_CASES: readonly (readonly [string, ReturnType<typeof key>, TextZoom, TextZoom | null])[] = [
  ["Ctrl Plus makes the text a step larger", key("="), 0, 1],
  ["Ctrl Shift Plus makes the text a step larger", key("+"), 1, 2],
  ["Command Plus makes the text a step larger on a Mac", key("=", { metaKey: true }), 0, 1],
  ["Ctrl Minus makes the text a step smaller", key("-"), 0, -1],
  ["Ctrl Zero puts the text back", key("0"), 2, 0],
  ["Ctrl Plus at the largest step stays there", key("="), 2, 2],
  ["Ctrl Minus at the smallest step stays there", key("-"), -1, -1],
  ["Plus without Ctrl is typing", key("=", {}), 0, null],
  ["Ctrl Alt Plus is another shortcut", key("=", { ctrlKey: true, altKey: true }), 0, null],
  ["Ctrl K is another shortcut", key("k"), 0, null],
];

for (const [name, event, current, expected] of KEY_CASES) {
  test(name, () => {
    assert.equal(nextTextZoom(event, current), expected);
  });
}

test("applyTextZoom marks the root for a step and clears it for the usual size", () => {
  const root = fakeRoot();
  applyTextZoom(2, root);
  assert.equal(root.attributes.get("data-text-zoom"), "2");
  applyTextZoom(0, root);
  assert.equal(root.attributes.has("data-text-zoom"), false);
});

test("persistTextZoom keeps the step for this browser", () => {
  const storage = fakeStorage();
  persistTextZoom(-1, storage);
  assert.equal(readTextZoom(storage), -1);
});

test("stepTextZoom takes the key, shows the new step and keeps it", () => {
  const storage = fakeStorage("1");
  const root = fakeRoot();
  let isPrevented = false;
  stepTextZoom({ ...key("="), preventDefault: () => void (isPrevented = true) }, storage, root);
  assert.deepEqual([isPrevented, root.attributes.get("data-text-zoom"), storage.values.get(TEXT_ZOOM_STORAGE_KEY)], [true, "2", "2"]);
});

test("stepTextZoom leaves every other key alone", () => {
  const storage = fakeStorage("1");
  const root = fakeRoot();
  let isPrevented = false;
  stepTextZoom({ ...key("Enter"), preventDefault: () => void (isPrevented = true) }, storage, root);
  assert.deepEqual([isPrevented, root.attributes.size, storage.values.get(TEXT_ZOOM_STORAGE_KEY)], [false, 0, "1"]);
});

test("Settings names each text size and steps between them", () => {
  assert.deepEqual(([-1, 0, 1, 2] as const).map(textZoomName), ["Small", "Normal", "Large", "Largest"]);
  assert.equal(nearTextZoom(0, 1), 1);
  assert.equal(nearTextZoom(2, 1), null);
  assert.equal(nearTextZoom(-1, -1), null);
});

test("a zoom from the keyboard reaches whoever shows the text size", () => {
  const storage = fakeStorage("0");
  const root = fakeRoot();
  let heard = 0;
  const stop = subscribeTextZoom(() => void (heard += 1));
  stepTextZoom({ ...key("="), preventDefault: () => {} }, storage, root);
  stop();
  stepTextZoom({ ...key("="), preventDefault: () => {} }, storage, root);
  assert.deepEqual([heard, storage.values.get(TEXT_ZOOM_STORAGE_KEY)], [1, "2"]);
});
