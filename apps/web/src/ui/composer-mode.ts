export type ComposerMode = "ask" | "away";

export const MODE_WORDS: Readonly<Record<ComposerMode, string>> = { ask: "Ask first", away: "Away" };

type ModeKeyEvent = { key: string; shiftKey: boolean; ctrlKey: boolean; altKey: boolean; metaKey: boolean };

export function nextMode(mode: ComposerMode): ComposerMode {
  return mode === "ask" ? "away" : "ask";
}

export function isModeShortcut(event: ModeKeyEvent): boolean {
  return event.key === "Tab" && event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey;
}

export function modeAccessibleName(mode: ComposerMode): string {
  return `Mode: ${MODE_WORDS[mode]}. Shift Tab switches`;
}
