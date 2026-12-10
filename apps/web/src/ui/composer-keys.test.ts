import assert from "node:assert/strict";
import test from "node:test";
import { escapeAction, isInterruptKey, isSendNowKey, type EscapeAction } from "./composer-keys.ts";

const ESCAPE_CASES: readonly (readonly [string, { isMenuOpen: boolean; canDismiss: boolean; canStop: boolean }, EscapeAction])[] = [
  ["an open menu closes before anything else", { isMenuOpen: true, canDismiss: true, canStop: true }, "close-menu"],
  ["the tour is left before a turn is stopped", { isMenuOpen: false, canDismiss: true, canStop: true }, "dismiss"],
  ["with nothing open a running turn stops", { isMenuOpen: false, canDismiss: false, canStop: true }, "stop"],
  ["with nothing open and nothing running Escape does nothing", { isMenuOpen: false, canDismiss: false, canStop: false }, "none"],
];

for (const [name, state, expected] of ESCAPE_CASES) {
  test(`Escape: ${name}`, () => {
    assert.equal(escapeAction(state), expected);
  });
}

const key = (parts: Partial<{ key: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }>) => ({ key: "Enter", ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...parts });

const SEND_NOW_KEYS: readonly (readonly [string, ReturnType<typeof key>, boolean])[] = [
  ["Ctrl Enter", key({ ctrlKey: true }), true],
  ["Command Enter", key({ metaKey: true }), true],
  ["Enter alone", key({}), false],
  ["Ctrl Shift Enter", key({ ctrlKey: true, shiftKey: true }), false],
  ["Ctrl Alt Enter", key({ ctrlKey: true, altKey: true }), false],
  ["Ctrl K", key({ key: "k", ctrlKey: true }), false],
];

for (const [name, event, expected] of SEND_NOW_KEYS) {
  test(`${name} ${expected ? "is" : "is not"} the send now key`, () => {
    assert.equal(isSendNowKey(event), expected);
  });
}

const NOTHING_SELECTED = { start: 4, end: 4 };

const INTERRUPT_KEYS: readonly (readonly [string, ReturnType<typeof key>, { start: number; end: number }, boolean])[] = [
  ["Ctrl C with nothing selected", key({ key: "c", ctrlKey: true }), NOTHING_SELECTED, true],
  ["Ctrl C under caps lock", key({ key: "C", ctrlKey: true }), NOTHING_SELECTED, true],
  ["Ctrl C over selected words", key({ key: "c", ctrlKey: true }), { start: 0, end: 4 }, false],
  ["Command C", key({ key: "c", metaKey: true }), NOTHING_SELECTED, false],
  ["Ctrl Shift C", key({ key: "c", ctrlKey: true, shiftKey: true }), NOTHING_SELECTED, false],
  ["Ctrl Alt C", key({ key: "c", ctrlKey: true, altKey: true }), NOTHING_SELECTED, false],
  ["C alone", key({ key: "c" }), NOTHING_SELECTED, false],
  ["Ctrl Enter", key({ ctrlKey: true }), NOTHING_SELECTED, false],
];

for (const [name, event, selection, expected] of INTERRUPT_KEYS) {
  test(`${name} ${expected ? "is" : "is not"} the interrupt key`, () => {
    assert.equal(isInterruptKey(event, selection), expected);
  });
}
