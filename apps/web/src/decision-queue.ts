import type { DecisionModel, ModelCard } from "./decision-model-api";
import type { BudgetCard, ElicitationCard, EventCard, KeyCard, SignInCard, SpendCard, UnreadableCard } from "./owner-cards-api.ts";
import type { LandingNeed } from "./shell/merge-train-model.ts";
import type { QuestionNote } from "./ui/cards/question-card";
import { OTHER_OPTION_ID } from "./ui/question-answer.ts";
import { producedPart, visualParts, type ProducedPart } from "./visual-schema.ts";
import type { AcpPermission, Approval, OwnerDecision, OwnerQuestion, PortfolioProposalSummary } from "./workspace-api";

export type Decision =
  | { kind: "permission"; id: string; createdAtMs: number; permission: AcpPermission }
  | { kind: "question"; id: string; createdAtMs: number; question: OwnerQuestion }
  | { kind: "approval"; id: string; createdAtMs: number; approval: Approval }
  | { kind: "plan"; id: string; createdAtMs: number; proposal: PortfolioProposalSummary }
  | { kind: "decision-model"; id: string; createdAtMs: number; card: ModelCard; model: DecisionModel }
  | { kind: "sign-in"; id: string; createdAtMs: number; card: SignInCard }
  | { kind: "key"; id: string; createdAtMs: number; card: KeyCard }
  | { kind: "elicitation"; id: string; createdAtMs: number; card: ElicitationCard }
  | { kind: "spend"; id: string; createdAtMs: number; card: SpendCard }
  | { kind: "budget"; id: string; createdAtMs: number; card: BudgetCard }
  | { kind: "unreadable"; id: string; createdAtMs: number; card: UnreadableCard }
  | { kind: "event"; id: string; createdAtMs: number; card: EventCard }
  | { kind: "landing"; id: string; landing: LandingNeed };

export type ModelProposal = { card: ModelCard; model: DecisionModel };

type TimedDecision = Exclude<Decision, { kind: "landing" }>;

export type DecisionSources = {
  permissions: readonly AcpPermission[];
  questions: readonly OwnerQuestion[];
  approvals: readonly Approval[];
  proposals: readonly PortfolioProposalSummary[];
  submittedPlanIds: readonly string[];
  modelProposals: readonly ModelProposal[];
  landings: readonly LandingNeed[];
  signIns: readonly SignInCard[];
  keys: readonly KeyCard[];
  elicitations: readonly ElicitationCard[];
  spends: readonly SpendCard[];
  budgets: readonly BudgetCard[];
  unreadables: readonly UnreadableCard[];
  events: readonly EventCard[];
};

const byAge = (a: TimedDecision, b: TimedDecision) => a.createdAtMs - b.createdAtMs || a.id.localeCompare(b.id);

/** Everything waiting on the owner, one card at a time. A permission request
 * expires, so those come first, soonest deadline on top; the rest wait oldest first. */
export function buildDecisionQueue(sources: DecisionSources, nowMs: number): Decision[] {
  const permissions = sources.permissions
    .filter((permission) => permission.expires_at_ms > nowMs)
    .slice()
    .sort((a, b) => a.expires_at_ms - b.expires_at_ms || a.id.localeCompare(b.id))
    .map((permission): TimedDecision => ({
      kind: "permission",
      id: `permission:${permission.chat_id}:${permission.turn_id}:${permission.id}`,
      createdAtMs: permission.created_at_ms,
      permission,
    }));
  const questions = sources.questions
    .filter((question) => question.answer === null)
    .map((question): TimedDecision => ({ kind: "question", id: `question:${question.project_id}:${question.id}`, createdAtMs: question.created_at_ms, question }));
  const approvals = sources.approvals
    .filter((approval) => approval.state === "awaiting_approval")
    .map((approval): TimedDecision => ({ kind: "approval", id: `approval:${approval.operation_id}`, createdAtMs: approval.created_at_ms, approval }));
  const plans = sources.proposals
    .filter((proposal) => proposal.state === "pending" && !sources.submittedPlanIds.includes(proposal.plan_id))
    .map(planDecision);
  const modelCards = sources.modelProposals.map(({ card, model }): TimedDecision => ({ kind: "decision-model", id: `decision-model:${card.id}`, createdAtMs: card.at_ms, card, model }));
  const signIns = sources.signIns.map((card): TimedDecision => ({ kind: "sign-in", id: `sign-in:${card.id}`, createdAtMs: card.created_at_ms, card }));
  const keys = sources.keys.map((card): TimedDecision => ({ kind: "key", id: `key:${card.id}`, createdAtMs: card.created_at_ms, card }));
  const elicitations = sources.elicitations.map((card): TimedDecision => ({ kind: "elicitation", id: `elicitation:${card.id}`, createdAtMs: card.created_at_ms, card }));
  const spends = sources.spends.map((card): TimedDecision => ({ kind: "spend", id: `spend:${card.id}`, createdAtMs: card.created_at_ms, card }));
  const budgets = sources.budgets.map((card): TimedDecision => ({ kind: "budget", id: `budget:${card.id}`, createdAtMs: card.created_at_ms, card }));
  const unreadables = sources.unreadables.map((card): TimedDecision => ({ kind: "unreadable", id: `unreadable:${card.id}`, createdAtMs: card.created_at_ms, card }));
  const events = sources.events
    .map((card): Extract<Decision, { kind: "event" }> => ({ kind: "event", id: card.kind === "review" ? `landing:${card.entry_id}` : card.id, createdAtMs: card.created_at_ms, card }))
    .sort(byAge);
  const reviews = new Set(sources.events.flatMap((card) => card.kind === "review" ? [card.entry_id] : []));
  const landings = sources.landings.filter((landing) => !reviews.has(landing.entry.id)).map((landing): Decision => ({ kind: "landing", id: `landing:${landing.entry.id}`, landing }));
  return [
    ...permissions,
    ...[...questions, ...approvals, ...plans, ...modelCards, ...signIns, ...keys, ...elicitations, ...spends, ...budgets, ...unreadables].sort(byAge),
    ...events.filter(({ card }) => card.kind !== "shipped"),
    ...landings,
    ...events.filter(({ card }) => card.kind === "shipped"),
  ];
}

function planDecision(proposal: PortfolioProposalSummary): Extract<Decision, { kind: "plan" }> {
  return { kind: "plan", id: `plan:${proposal.id}`, createdAtMs: proposal.created_at_ms, proposal };
}

export function commandCenterCards(queue: readonly Decision[], proposals: readonly PortfolioProposalSummary[], pinnedId: string | null): readonly Decision[] {
  if (pinnedId === null || queue.length > 0) return queue;
  const answered = proposals
    .filter((proposal) => proposal.state !== "pending")
    .map(planDecision)
    .find((decision) => decision.id === pinnedId);
  return answered ? [answered] : queue;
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
export function questionCopy(prompt: string): { question: string; notes: QuestionNote[]; evidence: ProducedPart[] } {
  const lines: QuestionNote[] = [];
  const evidence: ProducedPart[] = [];
  for (const part of visualParts(prompt, false)) {
    const produced = producedPart(part);
    if (produced) evidence.push(produced);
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
