import type { SteeringOperation } from "../workspace-api";
import type { KeyGlyph } from "./glyph-key";

export type SendKeyKind = Extract<KeyGlyph, "send" | "stop" | "now">;

export const SEND_KEY_LABELS: Readonly<Record<SendKeyKind, string>> = { send: "Send", stop: "Stop", now: "Send now" };

export const SENT_NOW_LINES: Readonly<Record<SteeringOperation["state"], { text: string; tone: "muted" | "danger" }>> = {
  pending: { text: "Sent now, not taken yet", tone: "muted" },
  accepted: { text: "Taken into the turn", tone: "muted" },
  rejected: { text: "Refused by the agent", tone: "danger" },
  not_sent: { text: "Not sent, the turn ended first", tone: "danger" },
  uncertain: { text: "Not confirmed, check before sending again", tone: "danger" },
};

/** While a turn runs and nothing is typed the key stops the turn; typed text is always sent. */
export function sendKeyKind(draft: string, canStop: boolean, canSendNow: boolean): SendKeyKind {
  if (draft.trim() === "") return canStop ? "stop" : "send";
  return canSendNow ? "now" : "send";
}
