import test from "node:test";
import assert from "node:assert/strict";
import packageJson from "../../package.json" with { type: "json" };
import { WHATS_NEW, type ReleaseNote } from "../ui/help/help-content.ts";
import { notePages, releaseDate } from "../ui/help/release-note.ts";
import { isUnseen, persistSeenVersion, readSeenVersion, releaseNote, SEEN_VERSION_KEY } from "./whats-new-model.ts";

const MIN_TITLE_WORDS = 2;
const MAX_TITLE_WORDS = 5;
const MAX_LINE_LENGTH = 100;
const MAX_NEXT_ITEMS = 8;
const VERSION = /^\d+\.\d+\.\d+(?:-\d+)?$/;
const DATE = /^\d{4}-\d{2}-\d{2}$/;
const ONE_SENTENCE = /^[A-Z][^.]*\.$/;
const MARKUP = /[*_`#<>[\]|\n]/;
const NOTES: readonly ReleaseNote[] = [
  { version: "2.0.1", date: "2026-12-20", changes: [{ title: "Command Center", line: "Cards wait one at a time." }], next: [] },
  { version: "2.0.0", date: "2026-12-14", changes: [{ title: "One CEO", line: "You talk to one CEO." }], next: ["The macOS sandbox"] },
];

function storageHolding(value: string | null = null) {
  const stored = new Map<string, string>(value === null ? [] : [[SEEN_VERSION_KEY, value]]);
  return { getItem: (key: string) => stored.get(key) ?? null, setItem: (key: string, written: string) => void stored.set(key, written) };
}

function launch(storage: ReturnType<typeof storageHolding>, running: string, notes: readonly ReleaseNote[] = NOTES): ReleaseNote | null {
  const note = releaseNote(running, notes);
  if (note === null || !isUnseen(readSeenVersion(storage), running)) return null;
  persistSeenVersion(running, storage);
  return note;
}

function versionRank(version: string): readonly number[] {
  const [release, prerelease] = version.split("-");
  return [...release.split(".").map(Number), prerelease === undefined ? Number.POSITIVE_INFINITY : Number(prerelease)];
}

function isNewer(version: string, than: string): boolean {
  const [ranked, other] = [versionRank(version), versionRank(than)];
  const differs = ranked.findIndex((part, at) => part !== other[at]);
  return differs !== -1 && ranked[differs] > other[differs];
}

function wordCount(text: string): number {
  return text.trim().split(/\s+/).length;
}

test("the note for a version is found by its version", () => {
  assert.deepEqual(releaseNote("2.0.0", NOTES), NOTES[1]);
});

test("a version without notes has no note, so nothing is invented", () => {
  assert.equal(releaseNote("2.0.2", NOTES), null);
});

const UNSEEN_CASES: readonly { seen: string | null; running: string; isUnseen: boolean; name: string }[] = [
  { seen: null, running: "2.0.1", isUnseen: true, name: "a first launch has not seen the running version's note" },
  { seen: "2.0.1", running: "2.0.1", isUnseen: false, name: "the same version again has been seen" },
  { seen: "2.0.0", running: "2.0.1", isUnseen: true, name: "a newer version has not been seen" },
  { seen: "2.0.1", running: "2.0.0", isUnseen: true, name: "going back to an older version shows that version's note" },
];

for (const { seen, running, isUnseen: expected, name } of UNSEEN_CASES) {
  test(name, () => {
    assert.equal(isUnseen(seen, running), expected);
  });
}

test("a first launch shows the note once, and a reload or a later launch shows it no more", () => {
  const storage = storageHolding();
  assert.deepEqual(launch(storage, "2.0.1"), NOTES[0]);
  assert.equal(readSeenVersion(storage), "2.0.1");
  assert.equal(launch(storage, "2.0.1"), null);
  assert.equal(launch(storage, "2.0.1"), null);
});

test("after an update the new version's note is shown once", () => {
  const storage = storageHolding("2.0.0");
  assert.deepEqual(launch(storage, "2.0.1"), NOTES[0]);
  assert.equal(launch(storage, "2.0.1"), null);
});

test("a version without notes shows nothing and keeps the last version seen", () => {
  const storage = storageHolding("2.0.1");
  assert.equal(launch(storage, "2.0.2"), null);
  assert.equal(readSeenVersion(storage), "2.0.1");
});

test("a note's pages are its changes, then one page of what comes next when it lists any", () => {
  assert.equal(notePages(NOTES[0]), 1);
  assert.equal(notePages(NOTES[1]), 2);
});

test("a release date reads as the day it names, whatever the time zone", () => {
  assert.equal(releaseDate("2026-12-09"), "December 9, 2026");
});

test("the newest note is the app's version", () => {
  assert.equal(WHATS_NEW[0]?.version, packageJson.version, `the first note in WHATS_NEW in src/ui/help/help-content.ts must be for ${packageJson.version}`);
});

test("notes run from the newest release to the oldest, one note per version", () => {
  WHATS_NEW.slice(1).forEach((older, at) => {
    const newer = WHATS_NEW[at];
    assert.ok(isNewer(newer.version, older.version), `${newer.version} comes before ${older.version}`);
    assert.ok(newer.date >= older.date, `${newer.version} of ${newer.date} is not older than ${older.version} of ${older.date}`);
  });
});

for (const note of WHATS_NEW) {
  test(`the note for ${note.version} has a real date and a version in release form`, () => {
    assert.match(note.version, VERSION);
    assert.match(note.date, DATE);
    assert.equal(new Date(`${note.date}T00:00:00Z`).toISOString().slice(0, 10), note.date);
  });

  test(`the note for ${note.version} is changes with a short title and one plain sentence each`, () => {
    assert.ok(note.changes.length > 0, "a note names at least one change");
    assert.equal(new Set(note.changes.map((change) => change.title)).size, note.changes.length, "titles are not repeated");
    for (const { title, line } of note.changes) {
      assert.ok(wordCount(title) >= MIN_TITLE_WORDS && wordCount(title) <= MAX_TITLE_WORDS && !title.endsWith("."), title);
      assert.match(line, ONE_SENTENCE);
      assert.ok(line.length <= MAX_LINE_LENGTH, `${line.length} characters: ${line}`);
      for (const text of [title, line]) assert.ok(text === text.trim() && !MARKUP.test(text), text);
    }
  });

  test(`the note for ${note.version} lists what comes next in a few short items`, () => {
    assert.ok(note.next.length <= MAX_NEXT_ITEMS, `${note.next.length} items`);
    for (const item of note.next) {
      assert.ok(wordCount(item) >= MIN_TITLE_WORDS && wordCount(item) <= MAX_TITLE_WORDS && !item.endsWith("."), item);
      assert.ok(item === item.trim() && !MARKUP.test(item), item);
    }
  });
}
