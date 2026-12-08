import type { KeyGlyph } from "./glyph-key";

export type SendKeyKind = Extract<KeyGlyph, "send" | "stop">;

/** While a turn runs and nothing is typed the key stops the turn; typed text is always sent. */
export function sendKeyKind(draft: string, canStop: boolean): SendKeyKind {
  return canStop && draft.trim() === "" ? "stop" : "send";
}
