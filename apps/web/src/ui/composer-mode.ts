export type ComposerMode = "checking" | "ask" | "away" | "saving" | "unreadable" | "unknown";

export const MODE_WORDS: Readonly<Record<ComposerMode, string>> = {
  checking: "Checking",
  ask: "Ask first",
  away: "Away",
  saving: "Saving report",
  unreadable: "Reset Away",
  unknown: "Unknown",
};

const MODE_NAMES: Readonly<Record<ComposerMode, string>> = {
  checking: "Mode: checking",
  ask: "Mode: Ask first. Shift Tab switches",
  away: "Mode: Away. Shift Tab switches",
  saving: "Mode: Away is saving its report",
  unreadable: "Away cannot be read: reset Away",
  unknown: "Mode: unknown",
};

type ModeKeyEvent = { key: string; shiftKey: boolean; ctrlKey: boolean; altKey: boolean; metaKey: boolean };

export function isModeShortcut(event: ModeKeyEvent): boolean {
  return event.key === "Tab" && event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey;
}

export function modeAccessibleName(mode: ComposerMode): string {
  return MODE_NAMES[mode];
}
