export type SendKey = "enter" | "ctrl-enter";
export type FollowUp = "queue" | "now";
export type ComposerPreferences = { sendKey: SendKey; followUp: FollowUp };
export type SendKeyAction = "send" | "send-now";

export const SEND_KEY_STORAGE_KEY = "goblins-send-key";
export const FOLLOW_UP_STORAGE_KEY = "goblins-follow-up";
export const DEFAULT_COMPOSER_PREFERENCES: ComposerPreferences = { sendKey: "enter", followUp: "queue" };

const SEND_KEYS: readonly SendKey[] = ["enter", "ctrl-enter"];
const FOLLOW_UPS: readonly FollowUp[] = ["queue", "now"];

type PreferenceReader = Pick<Storage, "getItem">;
type PreferenceWriter = Pick<Storage, "setItem">;
type KeyState = { key: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean };
type HelpKeyLine = { keys: readonly string[]; label: string };

function isSendKey(value: unknown): value is SendKey {
  return SEND_KEYS.some((key) => key === value);
}

function isFollowUp(value: unknown): value is FollowUp {
  return FOLLOW_UPS.some((followUp) => followUp === value);
}

export function readComposerPreferences(storage: PreferenceReader): ComposerPreferences {
  const sendKey = storage.getItem(SEND_KEY_STORAGE_KEY);
  const followUp = storage.getItem(FOLLOW_UP_STORAGE_KEY);
  return {
    sendKey: isSendKey(sendKey) ? sendKey : DEFAULT_COMPOSER_PREFERENCES.sendKey,
    followUp: isFollowUp(followUp) ? followUp : DEFAULT_COMPOSER_PREFERENCES.followUp,
  };
}

export function persistComposerPreferences(preferences: ComposerPreferences, storage: PreferenceWriter): void {
  storage.setItem(SEND_KEY_STORAGE_KEY, preferences.sendKey);
  storage.setItem(FOLLOW_UP_STORAGE_KEY, preferences.followUp);
}

function pressedSendKey(event: KeyState, sendKey: SendKey): "plain" | "other" | null {
  if (event.key !== "Enter") return null;
  const hasCommand = event.ctrlKey || event.metaKey;
  if (sendKey === "enter") {
    if (event.shiftKey) return null;
    return hasCommand && !event.altKey ? "other" : "plain";
  }
  if (!hasCommand || event.altKey) return null;
  return event.shiftKey ? "other" : "plain";
}

export function sendKeyAction(event: KeyState, preferences: ComposerPreferences, canSendNow: boolean): SendKeyAction | null {
  const pressed = pressedSendKey(event, preferences.sendKey);
  if (pressed === null) return null;
  if (!canSendNow) return "send";
  const wantsNow = preferences.followUp === "now" ? pressed === "plain" : pressed === "other";
  return wantsNow ? "send-now" : "send";
}

function keysOf(sendKey: SendKey, isOther: boolean): readonly string[] {
  if (sendKey === "enter") return isOther ? ["Ctrl", "Enter"] : ["Enter"];
  return isOther ? ["Ctrl", "Shift", "Enter"] : ["Ctrl", "Enter"];
}

export function sendHelpKeys(preferences: ComposerPreferences): readonly HelpKeyLine[] {
  const isQueueFirst = preferences.followUp === "queue";
  return [
    { keys: keysOf(preferences.sendKey, false), label: isQueueFirst ? "Send" : "Send now" },
    { keys: keysOf(preferences.sendKey, true), label: isQueueFirst ? "Send now" : "Queue" },
  ];
}

export function withSendKeys(keys: readonly HelpKeyLine[], preferences: ComposerPreferences): readonly HelpKeyLine[] {
  const at = keys.findIndex((key) => key.label === "Send");
  if (at < 0) return keys;
  const rest = keys.filter((key) => key.label !== "Send" && key.label !== "Send now");
  return [...rest.slice(0, at), ...sendHelpKeys(preferences), ...rest.slice(at)];
}

export function sendNowShortcuts(preferences: ComposerPreferences): string {
  const keys = keysOf(preferences.sendKey, preferences.followUp === "queue");
  if (!keys.includes("Ctrl")) return keys.join("+");
  const rest = keys.filter((key) => key !== "Ctrl").join("+");
  return `Control+${rest} Meta+${rest}`;
}

const listeners = new Set<() => void>();

export function subscribeComposerPreferences(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function changeComposerPreferences(preferences: ComposerPreferences, storage: PreferenceWriter): void {
  persistComposerPreferences(preferences, storage);
  listeners.forEach((listener) => listener());
}
