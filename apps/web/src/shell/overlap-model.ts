import type { LineRange, OverlapRecord, QuestEdits } from "../overlap-api.ts";
import type { QuestPlan } from "../settings-api.ts";
import type { AssignmentView, EditsView, OverlapView, QuestLinkView } from "../ui/quests/edit-types.ts";

type PlanNode = QuestPlan["runs"][number]["nodes"][number];
type Lines = { whole_file: boolean; lines: readonly LineRange[] };

export const HELD_PREFIX = "held before its next step:";
export const MAX_FILES_SHOWN = 12;
export const MAX_RANGES_SHOWN = 6;
export const MAX_REPORTED_SHOWN = 6;
export const MAX_OVERLAPS_SHOWN = 12;
export const MAX_PATH_SHOWN = 160;
const DECISION_ORDER: Readonly<Record<"open" | "ceo" | "owner", number>> = { open: 0, ceo: 1, owner: 2 };

export function isHeld(waitingReason: string | null | undefined): boolean {
  return waitingReason?.startsWith(HELD_PREFIX) ?? false;
}

export function planNodeFor(taskId: string, plans: readonly QuestPlan[]): PlanNode | null {
  return (
    plans
      .flatMap((plan) => plan.runs.flatMap((run) => run.nodes))
      .filter((node) => node.task_id === taskId)
      .at(-1) ?? null
  );
}

export function questLink(taskId: string, titles: ReadonlyMap<string, string>): QuestLinkView {
  return { taskId, title: titles.get(taskId) ?? null };
}

export function assignmentView(node: PlanNode | null, titles: ReadonlyMap<string, string>): AssignmentView | null {
  const assignment = node?.assignment;
  if (!assignment) return null;
  return { choice: assignment.choice, behind: assignment.choice === "new" ? null : questLink(assignment.behind, titles), reason: assignment.reason };
}

export function waitsForView(node: PlanNode | null, titles: ReadonlyMap<string, string>): QuestLinkView | null {
  return node?.waits_for ? questLink(node.waits_for, titles) : null;
}

function rangeText({ first_line, line_count }: LineRange): string {
  if (line_count === 0) return `before ${first_line}`;
  if (line_count === 1) return String(first_line);
  return `${first_line}-${first_line + line_count - 1}`;
}

export function rangesText({ whole_file, lines }: Lines): string {
  if (whole_file) return "Whole file";
  const [only] = lines;
  if (!only) return "No lines";
  if (lines.length === 1 && only.line_count === 0) return `Before line ${only.first_line}`;
  if (lines.length === 1 && only.line_count === 1) return `Line ${only.first_line}`;
  const shown = lines.slice(0, MAX_RANGES_SHOWN).map(rangeText).join(", ");
  const more = lines.length - MAX_RANGES_SHOWN;
  return more > 0 ? `Lines ${shown} and ${more} more` : `Lines ${shown}`;
}

export function shownPath(path: string): string {
  const characters = Array.from(path);
  return characters.length > MAX_PATH_SHOWN ? `…${characters.slice(1 - MAX_PATH_SHOWN).join("")}` : path;
}

export function continueChoices(overlap: OverlapRecord): string[] {
  const ids = overlap.quests.map((quest) => quest.task_id);
  if (overlap.decision === null) return ids;
  if (overlap.decision.decided_by === "ceo") return ids.filter((id) => id !== overlap.decision?.continues);
  return [];
}

function decisionRank(overlap: OverlapRecord): number {
  return DECISION_ORDER[overlap.decision?.decided_by ?? "open"];
}

function overlapView(overlap: OverlapRecord, taskId: string, titles: ReadonlyMap<string, string>): OverlapView {
  const choices = continueChoices(overlap);
  const quests = [...overlap.quests].sort((a, b) => Number(b.task_id === taskId) - Number(a.task_id === taskId));
  return {
    id: overlap.id,
    path: shownPath(overlap.path),
    marginLines: overlap.margin_lines,
    quests: quests.map((quest) => ({ quest: questLink(quest.task_id, titles), lines: rangesText(quest), isThisQuest: quest.task_id === taskId, canContinue: choices.includes(quest.task_id) })),
    decision: overlap.decision && { continues: questLink(overlap.decision.continues, titles), by: overlap.decision.decided_by, reason: overlap.decision.reason },
  };
}

export function editsView(edits: QuestEdits, titles: ReadonlyMap<string, string>, goblins: ReadonlyMap<string, string>): EditsView {
  const kept = new Set([...edits.overlaps].sort((a, b) => decisionRank(a) - decisionRank(b)).slice(0, MAX_OVERLAPS_SHOWN));
  return {
    files: edits.files.slice(0, MAX_FILES_SHOWN).map((file) => ({ id: file.path, path: shownPath(file.path), lines: rangesText(file) })),
    moreFiles: Math.max(0, edits.files.length - MAX_FILES_SHOWN),
    emptyNote: edits.files.length > 0 ? null : edits.observed_at_ms === null ? "Not checked yet" : "No changes yet",
    incomplete: edits.is_incomplete ? { reason: edits.incomplete_reason } : null,
    reported: edits.reported.slice(0, MAX_REPORTED_SHOWN).map((report) => ({ path: shownPath(report.path), goblin: goblins.get(report.chat_id) ?? null })),
    moreReported: Math.max(0, edits.reported.length - MAX_REPORTED_SHOWN),
    overlaps: edits.overlaps.filter((overlap) => kept.has(overlap)).map((overlap) => overlapView(overlap, edits.task_id, titles)),
    moreOverlaps: edits.overlaps.length - kept.size,
  };
}

export function withDecidedOverlap(edits: QuestEdits, decided: OverlapRecord): QuestEdits {
  return { ...edits, overlaps: edits.overlaps.map((overlap) => (overlap.id === decided.id ? decided : overlap)) };
}
