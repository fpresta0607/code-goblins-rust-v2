import { StateMark } from "../state-mark";
import type { ConnectionState } from "./connection-types";

const WORDS: Readonly<Record<Extract<ConnectionState, "off" | "denied" | "unknown">, { text: string; className: string }>> = {
  off: { text: "off", className: "text-muted" },
  denied: { text: "denied", className: "text-muted" },
  unknown: { text: "outcome unknown", className: "text-waiting" },
};

export function ConnectionMark({ state }: { state: ConnectionState }) {
  if (state === "on") return null;
  if (state === "done" || state === "waiting" || state === "working") return <StateMark state={state} />;
  const word = WORDS[state];
  return <span className={`text-xs ${word.className}`}>{word.text}</span>;
}
