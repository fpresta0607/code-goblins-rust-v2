import type { IconName } from "../../Icon";
import type { GoblinState } from "../goblin-art";

export const LEAVE_KEY = "F8";

export type Control = "watching" | "asking" | "driving";

export type ActingLead = { kind: "goblin"; persona: string; state: GoblinState } | { kind: "icon"; icon: IconName };

export type ActingView = { lead: ActingLead; text: string; detail: string | null };

export type BrowserLineView = { kind: "loading" } | { kind: "note" | "error"; text: string; canReconnect: boolean };
