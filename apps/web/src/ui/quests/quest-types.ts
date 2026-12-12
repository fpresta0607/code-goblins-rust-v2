import type { ReactNode } from "react";
import type { ProjectRule } from "../../settings-api";
import type { CheckResult } from "../check-result";
import type { GoblinState } from "../goblin-art";
import type { Loadable } from "../loadable";

export type CheckEvidenceView = {
  command: string | null;
  output: readonly string[];
  findings: readonly string[];
  facts: readonly { label: string; value: string }[];
};

export type QuestCheckView = {
  id: string;
  name: string;
  result: CheckResult;
  resultText: string;
  byline: string;
  evidence: CheckEvidenceView | null;
};

export type QuestStageView = {
  id: string;
  name: string;
  persona: string;
  goblin?: string;
  state: GoblinState;
  isReached: boolean;
  checks: Loadable<readonly QuestCheckView[]>;
};

export type QuestDetailView = {
  title: string;
  spendApprovals?: ReactNode;
  tier: string | null;
  acceptanceChecks?: readonly string[];
  rows: readonly (readonly QuestStageView[])[];
};

export type QuestRowView = {
  id: string;
  persona: string;
  state: GoblinState;
  title: string;
  label?: string;
  detail: ReactNode;
};

export type ProjectRules = {
  projectId: string;
  rules: readonly ProjectRule[];
};

export type QuestGroupView = {
  id: string;
  name: string | null;
  quests: readonly QuestRowView[];
  rules: Loadable<readonly ProjectRule[]> | null;
};
