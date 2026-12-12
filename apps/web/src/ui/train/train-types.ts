import type { CheckResult } from "../check-result";
import type { GoblinState } from "../goblin-art";
import type { QuestLinkView } from "../quests/edit-types";

export type TrainReasonView = { text: string; isPossibleMerge: boolean };

export type TrainHoldView = { since: string; reason: string | null };

export type TrainRowView = {
  id: string;
  quest: QuestLinkView;
  detail: string;
  mark: GoblinState;
  reason: TrainReasonView | null;
  note: string | null;
  canRemove: boolean;
  checks: CheckResult;
  pullRequestUrl: string | null;
};

export type TrainGroupView = {
  projectId: string;
  name: string;
  content: { kind: "rows"; hold: TrainHoldView | null; open: readonly TrainRowView[]; moreOpen: number; ended: readonly TrainRowView[]; outOfDate: string | null } | { kind: "error"; message: string };
};

export type LandingCardView = {
  entryId: string;
  taskId: string;
  persona: string;
  title: string;
  project: string;
  need: string;
  detail: string;
  reason: TrainReasonView | null;
  note: string | null;
  outOfDate: string | null;
  canRemove: boolean;
};

export type HoldControl = {
  busyProjectId: string | null;
  failure: { scope: string; message: string } | null;
  setHold: (projectId: string, reason: string | null) => Promise<boolean>;
};

export type RemovalState = { busyEntryId: string | null; failure: { entryId: string; message: string } | null };
