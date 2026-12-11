import test from "node:test";
import assert from "node:assert/strict";
import {
  DEFAULT_COMPOSER_PREFERENCES,
  FOLLOW_UP_STORAGE_KEY,
  SEND_KEY_STORAGE_KEY,
  changeComposerPreferences,
  readComposerPreferences,
  sendHelpKeys,
  sendKeyAction,
  sendNowShortcuts,
  subscribeComposerPreferences,
  withSendKeys,
  type ComposerPreferences,
  type SendKeyAction,
} from "./composer-preferences.ts";

function fakeStorage(initial: Readonly<Record<string, string>> = {}) {
  const values = new Map<string, string>(Object.entries(initial));
  return { values, getItem: (name: string) => values.get(name) ?? null, setItem: (name: string, value: string) => void values.set(name, value) };
}

const key = (parts: Partial<{ key: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }> = {}) => ({
  key: "Enter",
  ctrlKey: false,
  metaKey: false,
  shiftKey: false,
  altKey: false,
  ...parts,
});

const ENTER_QUEUE: ComposerPreferences = { sendKey: "enter", followUp: "queue" };
const ENTER_NOW: ComposerPreferences = { sendKey: "enter", followUp: "now" };
const CTRL_QUEUE: ComposerPreferences = { sendKey: "ctrl-enter", followUp: "queue" };
const CTRL_NOW: ComposerPreferences = { sendKey: "ctrl-enter", followUp: "now" };

test("with nothing stored the composer keeps Enter to send and queues during a turn", () => {
  assert.deepEqual(readComposerPreferences(fakeStorage()), DEFAULT_COMPOSER_PREFERENCES);
  assert.deepEqual(DEFAULT_COMPOSER_PREFERENCES, ENTER_QUEUE);
});

for (const stored of ["", "shift-enter", "__proto__", "ENTER"]) {
  test(`a stored send key of ${JSON.stringify(stored)} falls back to the default`, () => {
    assert.deepEqual(readComposerPreferences(fakeStorage({ [SEND_KEY_STORAGE_KEY]: stored, [FOLLOW_UP_STORAGE_KEY]: stored })), DEFAULT_COMPOSER_PREFERENCES);
  });
}

test("a change is kept and every open composer hears it", () => {
  const storage = fakeStorage();
  let heard = 0;
  const stop = subscribeComposerPreferences(() => (heard += 1));
  changeComposerPreferences(CTRL_NOW, storage);
  stop();
  changeComposerPreferences(ENTER_QUEUE, fakeStorage());
  assert.equal(heard, 1);
  assert.deepEqual(readComposerPreferences(storage), CTRL_NOW);
});

const ACTIONS: readonly (readonly [string, ComposerPreferences, ReturnType<typeof key>, boolean, SendKeyAction | null])[] = [
  ["Enter queues by default during a turn", ENTER_QUEUE, key(), true, "send"],
  ["Ctrl Enter sends now by default during a turn", ENTER_QUEUE, key({ ctrlKey: true }), true, "send-now"],
  ["Command Enter sends now by default during a turn", ENTER_QUEUE, key({ metaKey: true }), true, "send-now"],
  ["Ctrl Enter sends when no turn runs", ENTER_QUEUE, key({ ctrlKey: true }), false, "send"],
  ["Shift Enter adds a line", ENTER_QUEUE, key({ shiftKey: true }), true, null],
  ["Ctrl Shift Enter does nothing with Enter to send", ENTER_QUEUE, key({ ctrlKey: true, shiftKey: true }), true, null],
  ["Alt Enter still sends, as before", ENTER_QUEUE, key({ altKey: true }), true, "send"],
  ["Ctrl Alt Enter queues, as before", ENTER_QUEUE, key({ ctrlKey: true, altKey: true }), true, "send"],
  ["Ctrl K is not a send key", ENTER_QUEUE, key({ key: "k", ctrlKey: true }), true, null],
  ["Enter sends now when send now is the default", ENTER_NOW, key(), true, "send-now"],
  ["Ctrl Enter queues when send now is the default", ENTER_NOW, key({ ctrlKey: true }), true, "send"],
  ["Enter adds a line with Ctrl Enter to send", CTRL_QUEUE, key(), true, null],
  ["Ctrl Enter queues with Ctrl Enter to send", CTRL_QUEUE, key({ ctrlKey: true }), true, "send"],
  ["Ctrl Shift Enter sends now with Ctrl Enter to send", CTRL_QUEUE, key({ ctrlKey: true, shiftKey: true }), true, "send-now"],
  ["Ctrl Shift Enter sends when no turn runs with Ctrl Enter to send", CTRL_QUEUE, key({ ctrlKey: true, shiftKey: true }), false, "send"],
  ["Ctrl Alt Enter does nothing with Ctrl Enter to send", CTRL_QUEUE, key({ ctrlKey: true, altKey: true }), true, null],
  ["Ctrl Enter sends now when both are changed", CTRL_NOW, key({ metaKey: true }), true, "send-now"],
  ["Ctrl Shift Enter queues when both are changed", CTRL_NOW, key({ ctrlKey: true, shiftKey: true }), true, "send"],
];

for (const [name, preferences, event, canSendNow, expected] of ACTIONS) {
  test(name, () => {
    assert.equal(sendKeyAction(event, preferences, canSendNow), expected);
  });
}

test("Help lists the send keys the composer uses", () => {
  assert.deepEqual(sendHelpKeys(ENTER_QUEUE), [
    { keys: ["Enter"], label: "Send" },
    { keys: ["Ctrl", "Enter"], label: "Send now" },
  ]);
  assert.deepEqual(sendHelpKeys(CTRL_NOW), [
    { keys: ["Ctrl", "Enter"], label: "Send now" },
    { keys: ["Ctrl", "Shift", "Enter"], label: "Queue" },
  ]);
});

test("the send keys take the place of the defaults in the Help list", () => {
  const listed = [
    { keys: ["Ctrl", "K"], label: "Open anything" },
    { keys: ["Enter"], label: "Send" },
    { keys: ["Ctrl", "Enter"], label: "Send now" },
    { keys: ["Esc"], label: "Stop a goblin" },
  ];
  assert.deepEqual(withSendKeys(listed, ENTER_QUEUE), listed);
  assert.deepEqual(
    withSendKeys(listed, CTRL_QUEUE).map((line) => line.label),
    ["Open anything", "Send", "Send now", "Stop a goblin"],
  );
  assert.deepEqual(withSendKeys(listed, CTRL_QUEUE)[1]?.keys, ["Ctrl", "Enter"]);
  assert.deepEqual(withSendKeys([listed[0]], ENTER_NOW), [listed[0]]);
});

test("the field names its send now keys for assistive technology", () => {
  assert.equal(sendNowShortcuts(ENTER_QUEUE), "Control+Enter Meta+Enter");
  assert.equal(sendNowShortcuts(ENTER_NOW), "Enter");
  assert.equal(sendNowShortcuts(CTRL_QUEUE), "Control+Shift+Enter Meta+Shift+Enter");
  assert.equal(sendNowShortcuts(CTRL_NOW), "Control+Enter Meta+Enter");
});
