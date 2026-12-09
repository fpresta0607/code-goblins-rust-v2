import test from "node:test";
import assert from "node:assert/strict";
import packageJson from "../../package.json" with { type: "json" };
import { WHATS_NEW, type ReleaseNote } from "../ui/help/help-content.ts";
import { isUpdate, persistSeenVersion, readSeenVersion, releaseNote, SEEN_VERSION_KEY } from "./whats-new-model.ts";

const MAX_CHANGES = 6;
const MAX_TITLE_WORDS = 3;
const MARKUP = /[*_`#<>[\]|\n]/;
const NOTES: readonly ReleaseNote[] = [
  { version: "2.0.1", changes: [{ title: "Command Center", line: "Cards wait one at a time." }] },
  { version: "2.0.0", changes: [{ title: "One CEO", line: "You talk to one CEO." }] },
];

function storageHolding(value: string | null = null) {
  const stored = new Map<string, string>(value === null ? [] : [[SEEN_VERSION_KEY, value]]);
  return { getItem: (key: string) => stored.get(key) ?? null, setItem: (key: string, written: string) => void stored.set(key, written) };
}

function launch(storage: ReturnType<typeof storageHolding>, running: string, notes: readonly ReleaseNote[] = NOTES): ReleaseNote | null {
  const note = releaseNote(running, notes);
  const shown = note !== null && isUpdate(readSeenVersion(storage), running) ? note : null;
  persistSeenVersion(running, storage);
  return shown;
}

test("the note for a version is found by its version", () => {
  assert.deepEqual(releaseNote("2.0.0", NOTES), NOTES[1]);
});

test("a version without notes has no note, so nothing is invented", () => {
  assert.equal(releaseNote("2.0.2", NOTES), null);
});

const UPDATE_CASES: readonly { seen: string | null; running: string; isUpdate: boolean; name: string }[] = [
  { seen: null, running: "2.0.1", isUpdate: false, name: "a first launch is not an update" },
  { seen: "2.0.1", running: "2.0.1", isUpdate: false, name: "the same version again is not an update" },
  { seen: "2.0.0", running: "2.0.1", isUpdate: true, name: "a newer version is an update" },
  { seen: "2.0.1", running: "2.0.0", isUpdate: true, name: "going back to an older version shows that version's note" },
];

for (const { seen, running, isUpdate: expected, name } of UPDATE_CASES) {
  test(name, () => {
    assert.equal(isUpdate(seen, running), expected);
  });
}

test("after an update the note is shown once, and a reload or a later launch shows it no more", () => {
  const storage = storageHolding("2.0.0");
  assert.deepEqual(launch(storage, "2.0.1"), NOTES[0]);
  assert.equal(launch(storage, "2.0.1"), null);
  assert.equal(launch(storage, "2.0.1"), null);
});

test("a first launch shows nothing and remembers the version, so the next update is noticed", () => {
  const storage = storageHolding();
  assert.equal(launch(storage, "2.0.0"), null);
  assert.equal(readSeenVersion(storage), "2.0.0");
  assert.deepEqual(launch(storage, "2.0.1"), NOTES[0]);
});

test("an update to a version without notes shows nothing", () => {
  const storage = storageHolding("2.0.1");
  assert.equal(launch(storage, "2.0.2"), null);
  assert.equal(readSeenVersion(storage), "2.0.2");
});

test("the running version has a What's New note", () => {
  assert.ok(
    releaseNote(packageJson.version, WHATS_NEW),
    `What's New has no note for the running version ${packageJson.version}: add one to WHATS_NEW in src/ui/help/help-content.ts when the version changes`,
  );
});

test("each version has one note", () => {
  const versions = WHATS_NEW.map((note) => note.version);
  assert.deepEqual(versions, [...new Set(versions)]);
});

for (const note of WHATS_NEW) {
  test(`the note for ${note.version} is a few changes, each a short title and one plain line`, () => {
    assert.ok(note.changes.length > 0 && note.changes.length <= MAX_CHANGES, `${note.changes.length} changes`);
    for (const { title, line } of note.changes) {
      assert.ok(title.trim().split(/\s+/).length <= MAX_TITLE_WORDS && !title.endsWith("."), title);
      for (const text of [title, line]) assert.ok(text.length > 0 && text === text.trim() && !MARKUP.test(text), text);
    }
  });
}
