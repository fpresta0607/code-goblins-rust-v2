import type { Loadable } from "../loadable";

export type QuestLinkView = { taskId: string; title: string | null };

export type AssignmentView = { choice: "join" | "queue" | "new"; behind: QuestLinkView | null; reason: string };

export type ChangedFileView = { id: string; path: string; lines: string };

export type ReportedView = { path: string; goblin: string | null };

export type OverlapQuestView = { quest: QuestLinkView; lines: string; isThisQuest: boolean; canContinue: boolean };

export type OverlapDecisionView = { continues: QuestLinkView; by: "ceo" | "owner"; reason: string };

export type OverlapView = { id: string; path: string; marginLines: number; quests: readonly OverlapQuestView[]; decision: OverlapDecisionView | null };

export type EditsView = {
  files: readonly ChangedFileView[];
  moreFiles: number;
  emptyNote: string | null;
  incomplete: { reason: string | null } | null;
  reported: readonly ReportedView[];
  moreReported: number;
  overlaps: readonly OverlapView[];
  moreOverlaps: number;
};

export type DecisionState = { busyOverlapId: string | null; failure: { overlapId: string; message: string } | null };

export type QuestWorkView = {
  assignment: AssignmentView | null;
  waitsFor: QuestLinkView | null;
  edits: Loadable<EditsView> | null;
  decision: DecisionState;
};
