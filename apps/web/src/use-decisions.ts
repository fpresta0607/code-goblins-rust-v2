import { useEffect, useMemo, useRef, useState } from "react";
import type { DecisionModelLink, ModelCard } from "./decision-model-api";
import { buildDecisionQueue, cardPosition, commandCenterCards, type Decision, type ModelProposal } from "./decision-queue";
import type { OperationIntents } from "./operation-intents";
import type { BudgetCard, ElicitationAnswer, ElicitationCard, EventCard, KeyCard, OwnerCard, OwnerCardsClient, SignInCard, SpendCard, UnreadableCard } from "./owner-cards-api";
import type { LandingNeed } from "./shell/merge-train-model";
import { notesRefusal, reviseInput, type NotesRefusal, type PlanNote, type PlanReviewDraft } from "./plan-notes";
import { useReloadWhenChanged } from "./shell/use-reload-when-changed";
import { failureWithStatus, loadableFromError } from "./ui/loadable";
import { errorMessage, usePolled } from "./use-polled";
import type { AcpPermission, Approval, OwnerDecision, OwnerQuestion, PortfolioProposalSummary, WorkspaceClient } from "./workspace-api";

export const POLL_INTERVAL_MS = 2500;
const NO_PROPOSALS: readonly PortfolioProposalSummary[] = [];
const NO_MODEL_PROPOSALS: readonly ModelProposal[] = [];
const NO_OWNER_CARDS: readonly OwnerCard[] = [];

/** Everything waiting on the owner, read from the controller, and the calls
 * that answer it. An answer is sent once; the card leaves when the controller
 * stops reporting it, not when the request returns. */
export function useDecisions(api: WorkspaceClient, intents: OperationIntents, decisionModel: DecisionModelLink, landings: readonly LandingNeed[], ownerCards: OwnerCardsClient) {
  const sources = usePolled(async (signal) => {
    const [permissions, questions, approvals, proposals, plans] = await Promise.all([
      api.acpPermissions(signal),
      api.questions(signal),
      api.approvals(signal),
      api.portfolioProposals(signal),
      api.portfolioPlans(signal),
    ]);
    return { permissions, questions, approvals, proposals, submittedPlanIds: plans.map((plan) => plan.id) };
  }, POLL_INTERVAL_MS);
  const modelProposals = usePolled(async (signal): Promise<readonly ModelProposal[]> => {
    try {
      const cards = await decisionModel.client.cards(signal);
      decisionModel.wasServed.current = true;
      if (cards.length === 0) return NO_MODEL_PROPOSALS;
      const model = await decisionModel.client.settings(signal);
      return cards.map((card) => ({ card, model }));
    } catch (error) {
      if (loadableFromError(error).status === "unavailable" && !decisionModel.wasServed.current) return NO_MODEL_PROPOSALS;
      throw new Error(failureWithStatus(error));
    }
  }, POLL_INTERVAL_MS);
  useReloadWhenChanged(String(decisionModel.version), modelProposals.refresh);
  const ownerCardsServed = useRef(false);
  const owned = usePolled(async (signal) => {
    try {
      const cards = await ownerCards.cards(signal);
      ownerCardsServed.current = true;
      return cards;
    } catch (error) {
      if (loadableFromError(error).status === "unavailable" && !ownerCardsServed.current) return { cards: NO_OWNER_CARDS, spendApprovals: [] };
      throw new Error(failureWithStatus(error));
    }
  }, POLL_INTERVAL_MS);
  const allOwnerCards = owned.value?.cards ?? NO_OWNER_CARDS;
  const signIns: readonly SignInCard[] = useMemo(() => allOwnerCards.filter((card): card is SignInCard => card.kind === "sign_in"), [allOwnerCards]);
  const keys: readonly KeyCard[] = useMemo(() => allOwnerCards.filter((card): card is KeyCard => card.kind === "key"), [allOwnerCards]);
  const elicitations: readonly ElicitationCard[] = useMemo(() => allOwnerCards.filter((card): card is ElicitationCard => card.kind === "elicitation"), [allOwnerCards]);
  const spends: readonly SpendCard[] = useMemo(() => allOwnerCards.filter((card): card is SpendCard => card.kind === "spend"), [allOwnerCards]);
  const budgets: readonly BudgetCard[] = useMemo(() => allOwnerCards.filter((card): card is BudgetCard => card.kind === "budget_spent" || card.kind === "missing_acceptance_checks"), [allOwnerCards]);
  const unreadables: readonly UnreadableCard[] = useMemo(() => allOwnerCards.filter((card): card is UnreadableCard => card.kind === "unreadable"), [allOwnerCards]);
  const events = useMemo(() => allOwnerCards.filter((card): card is EventCard => ["review", "shipped", "update_ready", "ceo_stopped"].includes(card.kind)), [allOwnerCards]);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [reviewDrafts] = useState(() => new Map<string, PlanReviewDraft>());
  const [failure, setFailure] = useState<{ id: string; message: string } | null>(null);
  const isInFlight = useRef(false);
  const { value, refresh } = sources;
  const modelValue = modelProposals.value ?? NO_MODEL_PROPOSALS;
  const queue: readonly Decision[] = useMemo(() => (value ? buildDecisionQueue({ ...value, modelProposals: modelValue, landings, signIns, keys, elicitations, spends, budgets, unreadables, events }, Date.now()) : []), [value, modelValue, landings, signIns, keys, elicitations, spends, budgets, unreadables, events]);

  // A card the owner is looking at is pinned by its ID: one arriving ahead of it must not slide under a pending click.
  const [pinnedId, setPinnedId] = useState<string | null>(null);
  const lastPosition = useRef(0);
  const cards = commandCenterCards(queue, value?.proposals ?? NO_PROPOSALS, pinnedId);
  const position = cardPosition(cards, pinnedId, lastPosition.current);
  const current = cards.at(position);
  useEffect(() => {
    lastPosition.current = position;
  }, [position]);

  /** Resolves to what the controller answered, or null when nothing was accepted. */
  const answer = async <Result>(id: string, send: () => Promise<Result>): Promise<Result | null> => {
    if (isInFlight.current) return null;
    isInFlight.current = true;
    setBusyId(id);
    setFailure(null);
    try {
      return await send();
    } catch (error) {
      setFailure({ id, message: errorMessage(error) });
      return null;
    } finally {
      isInFlight.current = false;
      setBusyId(null);
      refresh();
      owned.refresh();
    }
  };

  return {
    queue,
    cards,
    position,
    current,
    pinCard: setPinnedId,
    showCard: (next: number) => setPinnedId(cards.at(next)?.id ?? null),
    isLoading: sources.isLoading,
    error: sources.error,
    modelError: modelProposals.error,
    cardsError: owned.error,
    refreshCards: owned.refresh,
    spendApprovals: owned.value?.spendApprovals ?? [],
    withdrawSpend: (id: string) => answer(id, () => ownerCards.withdrawSpend(id)),
    busyId,
    failure,
    reviewDrafts,
    history: value?.questions.filter((question) => question.answer !== null && question.chat_id) ?? [],
    answerQuestion: (id: string, question: OwnerQuestion, decision: OwnerDecision, attachments?: string[]) => answer(id, () => api.answerQuestion(question, decision, attachments)),
    correctAnswer: (id: string, question: OwnerQuestion, revision: number, text: string) => answer(id, () => api.correctAnswer(question, revision, text)),
    approveMerge: (id: string, card: Extract<EventCard, { kind: "review" }>) => answer(id, () => ownerCards.approveMerge(card)),
    acknowledge: (id: string, card: Exclude<EventCard, { kind: "review" }>) => answer(id, () => ownerCards.acknowledge(card)),
    decidePermission: (id: string, permission: AcpPermission, optionIndex: number | null) => answer(id, () => api.decideAcpPermission(permission, optionIndex)),
    decideApproval: (id: string, approval: Approval, isApproved: boolean) => answer(id, () => api.decideApproval(approval, isApproved)),
    settleModelCard: (id: string, card: ModelCard, isApplied: boolean) =>
      answer(id, async () => {
        try {
          return await (isApplied ? decisionModel.client.applyCard(card) : decisionModel.client.declineCard(card));
        } finally {
          decisionModel.invalidate();
        }
      }),
    answerElicitation: (id: string, card: ElicitationCard, given: ElicitationAnswer) => answer(id, async () => (await ownerCards.answer(card, given), true)),
    allowSpend: (id: string, card: SpendCard) => answer(id, async () => (await ownerCards.allowSpend(card), true)),
    declineSpend: (id: string, card: SpendCard) => answer(id, async () => (await ownerCards.declineSpend(card), true)),
    declineKey: (id: string, card: KeyCard) => answer(id, async () => (await ownerCards.declineKey(card), true)),
    dismissCard: (id: string, card: UnreadableCard) => answer(id, async () => (await ownerCards.dismiss(card), true)),
    approvePlan: (id: string, proposal: PortfolioProposalSummary) => answer(id, () => api.approveProposal(proposal.id)),
    declinePlan: (id: string, proposal: PortfolioProposalSummary, note: string) => answer(id, () => api.declineProposal(proposal.id, note.trim() || null)),
    revisePlan: (id: string, proposal: PortfolioProposalSummary, revision: number, notes: readonly PlanNote[]) =>
      answer(id, async (): Promise<NotesRefusal | "sent"> => {
        const scope = `revise:${proposal.id}`;
        let outcome: NotesRefusal | "sent" = "sent";
        try {
          await api.reviseProposal(proposal.id, reviseInput(intents.operation(scope, { revision, notes }), revision, notes));
        } catch (error) {
          const refusal = notesRefusal(error);
          if (!refusal) throw error;
          outcome = refusal;
        }
        intents.complete(scope);
        return outcome;
      }),
  };
}

export type Decisions = ReturnType<typeof useDecisions>;
