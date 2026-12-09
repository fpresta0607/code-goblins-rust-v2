import test from "node:test";
import assert from "node:assert/strict";
import { appendDictation, dictationKey, dictationTarget, type DictationTarget } from "./dictation.ts";

const key = (type: string, code: string, key: string, held: { ctrl?: boolean; shift?: boolean; alt?: boolean; meta?: boolean; repeat?: boolean } = {}) => ({
  type,
  code,
  key,
  ctrlKey: held.ctrl ?? false,
  shiftKey: held.shift ?? false,
  altKey: held.alt ?? false,
  metaKey: held.meta ?? false,
  repeat: held.repeat ?? false,
});

const KEY_CASES: readonly { name: string; event: ReturnType<typeof key>; expected: ReturnType<typeof dictationKey> }[] = [
  { name: "pressing Ctrl Shift Space starts listening and is kept from the page", event: key("keydown", "Space", " ", { ctrl: true, shift: true }), expected: { action: "start", swallow: true } },
  { name: "a held Ctrl Shift Space that repeats starts nothing more", event: key("keydown", "Space", " ", { ctrl: true, shift: true, repeat: true }), expected: { action: null, swallow: true } },
  { name: "releasing Space stops listening", event: key("keyup", "Space", " ", { ctrl: true, shift: true }), expected: { action: "stop", swallow: true } },
  { name: "releasing Ctrl first also stops, and the release still reaches the page", event: key("keyup", "ControlLeft", "Control", { shift: true }), expected: { action: "stop", swallow: false } },
  { name: "releasing Shift first also stops", event: key("keyup", "ShiftLeft", "Shift", { ctrl: true }), expected: { action: "stop", swallow: false } },
  { name: "Space alone is typing", event: key("keydown", "Space", " "), expected: null },
  { name: "Ctrl Space alone is not dictation", event: key("keydown", "Space", " ", { ctrl: true }), expected: null },
  { name: "Ctrl Alt Shift Space is not dictation", event: key("keydown", "Space", " ", { ctrl: true, shift: true, alt: true }), expected: null },
  { name: "Meta Ctrl Shift Space is not dictation", event: key("keydown", "Space", " ", { ctrl: true, shift: true, meta: true }), expected: null },
  { name: "another key is not dictation", event: key("keydown", "KeyA", "A", { ctrl: true, shift: true }), expected: null },
];

for (const { name, event, expected } of KEY_CASES) {
  test(`dictation keys: ${name}`, () => {
    assert.deepEqual(dictationKey(event), expected);
  });
}

const APPEND_CASES: readonly (readonly [string, string, string, string])[] = [
  ["words go into an empty draft as they were heard", "", " rerun the suite ", "rerun the suite"],
  ["words join a draft after one space", "Pip,", "rerun the suite", "Pip, rerun the suite"],
  ["trailing space in the draft is not doubled", "Pip, ", "rerun the suite", "Pip, rerun the suite"],
  ["nothing heard leaves the draft as it was", "Pip,", "  ", "Pip,"],
];

for (const [name, prior, heard, expected] of APPEND_CASES) {
  test(`dictated words: ${name}`, () => {
    assert.equal(appendDictation(prior, heard), expected);
  });
}

const ceo: DictationTarget = { chatId: "ceo-chat", tileId: null };
const pip: DictationTarget = { chatId: "pip-chat", tileId: "tile-pip" };
const moss: DictationTarget = { chatId: "moss-chat", tileId: "tile-moss" };

const TARGET_CASES: readonly { name: string; targets: readonly DictationTarget[]; focusedTileId: string | null; expected: DictationTarget | null }[] = [
  { name: "the composer of the tile that has focus", targets: [ceo, pip, moss], focusedTileId: "tile-moss", expected: moss },
  { name: "the CEO's composer when no tile has focus", targets: [ceo, pip, moss], focusedTileId: null, expected: ceo },
  { name: "the CEO's composer when the focused tile has no composer", targets: [ceo, pip], focusedTileId: "tile-files", expected: ceo },
  { name: "the one composer on a phone, where one pane shows", targets: [pip], focusedTileId: null, expected: pip },
  { name: "nothing when no composer is on screen", targets: [], focusedTileId: null, expected: null },
  { name: "nothing when two tiles show and neither has focus without a CEO", targets: [pip, moss], focusedTileId: null, expected: null },
];

for (const { name, targets, focusedTileId, expected } of TARGET_CASES) {
  test(`dictation goes to ${name}`, () => {
    assert.deepEqual(dictationTarget(targets, focusedTileId), expected);
  });
}
