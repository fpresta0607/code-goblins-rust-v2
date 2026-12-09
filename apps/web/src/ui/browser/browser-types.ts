import type { IconName } from "../../Icon";
import type { GoblinState } from "../goblin-art";

export const LEAVE_KEY = "F8";

export type Control = "watching" | "asking" | "driving";

export type ActingLead = { kind: "goblin"; persona: string; state: GoblinState } | { kind: "icon"; icon: IconName };

export type ActingView = { lead: ActingLead; text: string; detail: string | null };

export type BrowserLineView = { kind: "loading" } | { kind: "note" | "error"; text: string; canReconnect: boolean };

export type GoblinIdentity = { name: string; persona: string; state: GoblinState };

export type TabOwnerView = { kind: "you" } | ({ kind: "goblin" } & GoblinIdentity);

export type TabRowView = { id: string; title: string; address: string; owner: TabOwnerView; isShown: boolean };

export type SiteCardView = {
  id: string;
  name: string;
  project: string;
  goblins: readonly GoblinIdentity[];
  isAnswering: boolean;
  when: string | null;
  label: string;
  pictureDigest: string | null;
};
