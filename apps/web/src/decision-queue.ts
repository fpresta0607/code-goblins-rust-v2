import type { QuestionNote } from "./ui/cards/question-card";
import { OTHER_OPTION_ID } from "./ui/question-answer.ts";
import { visualParts, type Widget } from "./visual-schema.ts";
import type { AcpPermission, Approval, OwnerDecision, OwnerQuestion, PortfolioProposalSummary } from "./workspace-api";

export type Decision =
  | { kind: "permission"; id: string; createdAtMs: number; permission: AcpPermission }
  | { kind: "question"; id: string; createdAtMs: number; question: OwnerQuestion }
  | { kind: "approval"; id: string; createdAtMs: number; approval: Approval }
  | { kind: "plan"; id: string; createdAtMs: number; proposal: PortfolioProposalSummary };

export type DecisionSources = {
  permissions: readonly AcpPermission[];
  questions: readonly OwnerQuestion[];
  approvals: readonly Approval[];
  proposals: readonly PortfolioProposalSummary[];
  submittedPlanIds: readonly string[];
};

const byAge = (a: Decision, b: Decision) => a.createdAtMs - b.createdAtMs || a.id.localeCompare(b.id);

/** Everything waiting on the owner, one card at a time. A permission request
 * expires, so those come first, soonest deadline on top; the rest wait oldest first. */
export function buildDecisionQueue(sources: DecisionSources, nowMs: number): Decision[] {
  const permissions = sources.permissions
    .filter((permission) => permission.expires_at_ms > nowMs)
    .slice()
    .sort((a, b) => a.expires_at_ms - b.expires_at_ms || a.id.localeCompare(b.id))
    .map((permission): Decision => ({
      kind: "permission",
      id: `permission:${permission.chat_id}:${permission.turn_id}:${permission.id}`,
      createdAtMs: permission.created_at_ms,
      permission,
    }));
  const questions = sources.questions
    .filter((question) => question.answer === null)
    .map((question): Decision => ({ kind: "question", id: `question:${question.project_id}:${question.id}`, createdAtMs: question.created_at_ms, question }));
  const approvals = sources.approvals
    .filter((approval) => approval.state === "awaiting_approval")
    .map((approval): Decision => ({ kind: "approval", id: `approval:${approval.operation_id}`, createdAtMs: approval.created_at_ms, approval }));
  // A plan submitted before approvals were recorded has no answer and still needs none.
  const plans = sources.proposals
    .filter((proposal) => proposal.state === "pending" && !sources.submittedPlanIds.includes(proposal.plan_id))
    .map(planDecision);
  return [...permissions, ...[...questions, ...approvals, ...plans].sort(byAge)];
}

function planDecision(proposal: PortfolioProposalSummary): Extract<Decision, { kind: "plan" }> {
  return { kind: "plan", id: `plan:${proposal.id}`, createdAtMs: proposal.created_at_ms, proposal };
}

/** What the Command Center pages through: everything waiting, and the plan on screen once it is answered,
 * so the owner sees the recorded answer on the card where they gave it. It stays until they leave the card. */
export function commandCenterCards(queue: readonly Decision[], proposals: readonly PortfolioProposalSummary[], pinnedId: string | null, lastPosition: number): readonly Decision[] {
  if (pinnedId === null || queue.some((decision) => decision.id === pinnedId)) return queue;
  const answered = proposals
    .filter((proposal) => proposal.state !== "pending")
    .map(planDecision)
    .find((decision) => decision.id === pinnedId);
  if (!answered) return queue;
  const position = Math.max(0, Math.min(lastPosition, queue.length));
  return [...queue.slice(0, position), answered, ...queue.slice(position)];
}

/** Keeps the owner on the same card while others resolve around it. */
export function cardPosition(queue: readonly Decision[], selectedId: string | null, lastPosition: number): number {
  const selected = queue.findIndex((decision) => decision.id === selectedId);
  if (selected >= 0) return selected;
  return Math.max(0, Math.min(lastPosition, queue.length - 1));
}

export function formatAge(createdAtMs: number, nowMs: number): string {
  const minutes = Math.floor((nowMs - createdAtMs) / 60_000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m`;
  if (minutes < 60 * 24) return `${Math.floor(minutes / 60)}h`;
  return `${Math.floor(minutes / (60 * 24))}d`;
}

function plainLine(line: string): QuestionNote {
  const text = line.replace(/^(?:#+|[-*]|\d+\.)\s+/, "").trim();
  const strong = /^\*\*(.+)\*\*$/.exec(text);
  return strong ? { text: strong[1], isStrong: true } : { text };
}

/** A question's prompt as the card shows it: the question, short notes, then its evidence. */
export function questionCopy(prompt: string): { question: string; notes: QuestionNote[]; evidence: Widget[] } {
  const lines: QuestionNote[] = [];
  const evidence: Widget[] = [];
  for (const part of visualParts(prompt, false)) {
    if (part.kind === "widget") evidence.push(part.widget);
    if (part.kind !== "markdown") continue;
    for (const line of part.text.split("\n")) {
      if (line.trim()) lines.push(plainLine(line.trim()));
    }
  }
  const [first, ...notes] = lines;
  return { question: first?.text ?? "", notes, evidence };
}

export function questionOptionId(choiceIndex: number): string {
  return String(choiceIndex);
}

export function questionDecision(selectedId: string, otherText: string): OwnerDecision {
  if (selectedId === OTHER_OPTION_ID) return { kind: "custom", text: otherText.trim() };
  return { kind: "choice", index: Number(selectedId) };
}

/** The one-time options a permission request offers, by what they do. */
export function permissionChoices(permission: AcpPermission): { allowIndex: number | null; rejectIndex: number | null } {
  const indexOf = (kind: "allow_once" | "reject_once") => permission.options.find((option) => option.kind === kind)?.index ?? null;
  return { allowIndex: indexOf("allow_once"), rejectIndex: indexOf("reject_once") };
}
