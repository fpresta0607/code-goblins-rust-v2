import type { IconName } from "../../Icon";

export type HelpStartId = "quest" | "card" | "away" | "tile";
export type HelpStart = { id: HelpStartId; icon: IconName; name: string; detail: string };
export type HelpKey = { keys: readonly string[]; label: string };

/** The four ways to start. */
export const HELP_STARTS: readonly HelpStart[] = [
  { id: "quest", icon: "send", name: "Give the CEO a quest", detail: "say what you want built" },
  { id: "card", icon: "inbox", name: "Answer a card", detail: "the green button means one is waiting" },
  { id: "away", icon: "moon", name: "Go away", detail: "the CEO decides and reports back" },
  { id: "tile", icon: "plus", name: "Open a tile", detail: "terminal, browser, files, Git" },
];

/** The keys worth knowing. */
export const HELP_KEYS: readonly HelpKey[] = [
  { keys: ["Ctrl", "K"], label: "Open anything" },
  { keys: ["Shift", "Tab"], label: "Ask first or Away" },
  { keys: ["Enter"], label: "Send" },
  { keys: ["Esc"], label: "Stop a goblin" },
];
