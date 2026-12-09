import { useEffect, useMemo, useRef, useState } from "react";
import { buildDecisionQueue, cardPosition, commandCenterCards, type Decision } from "./decision-queue";
import type { OperationIntents } from "./operation-intents";
import type { LandingNeed } from "./shell/merge-train-model";
import { isChangedSinceShown, type PlanEditDraft, type PlanGraph } from "./plan-graph";
import { notesRefusal, reviseInput, type NotesRefusal, type PlanNote, type PlanReviewDraft } from "./plan-notes";
import { errorMessage, usePolled } from "./use-polled";
import type { AcpPermission, Approval, OwnerDecision, OwnerQuestion, PortfolioProposalSummary, WorkspaceClient } from "./workspace-api";

const POLL_INTERVAL_MS = 2500;

const orChanged = <Result>(sent: Promise<Result>): Promise<Result | "changed"> =>
  sent.catch((error: unknown) => {
    if (isChangedSinceShown(error)) return "changed" as const;
    throw error;
  });
const NO_PROPOSALS: readonly PortfolioProposalSummary[] = [];

/** Everything waiting on the owner, read from the controller, and the calls
 * that answer it. An answer is sent once; the card leaves when the controller
 * stops reporting it, not when the request returns. */
export function useDecisions(api: WorkspaceClient, intents: OperationIntents, landings: readonly LandingNeed[]) {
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
  const [busyId, setBusyId] = useState<string | null>(null);
  const [reviewDrafts] = useState(() => new Map<string, PlanReviewDraft>());
  const [editDrafts] = useState(() => new Map<string, PlanEditDraft>());
  const [failure, setFailure] = useState<{ id: string; message: string } | null>(null);
  const isInFlight = useRef(false);
  const { value, refresh } = sources;
  const queue: readonly Decision[] = useMemo(() => (value ? buildDecisionQueue({ ...value, landings }, Date.now()) : []), [value, landings]);

  // A card the owner is looking at is pinned by its ID: one arriving ahead of it must not slide under a pending click.
  const [pinnedId, setPinnedId] = useState<string | null>(null);
  const lastPosition = useRef(0);
  const cards = commandCenterCards(queue, value?.proposals ?? NO_PROPOSALS, pinnedId, lastPosition.current);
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
    busyId,
    failure,
    reviewDrafts,
    editDrafts,
    clearFailure: () => setFailure(null),
    answerQuestion: (id: string, question: OwnerQuestion, decision: OwnerDecision) => answer(id, () => api.answerQuestion(question, decision)),
    decidePermission: (id: string, permission: AcpPermission, optionIndex: number | null) => answer(id, () => api.decideAcpPermission(permission, optionIndex)),
    decideApproval: (id: string, approval: Approval, isApproved: boolean) => answer(id, () => api.decideApproval(approval, isApproved)),
    approvePlan: (id: string, proposal: PortfolioProposalSummary, revision?: number) => answer(id, () => orChanged(api.approveProposal(proposal.id, revision))),
    declinePlan: (id: string, proposal: PortfolioProposalSummary, note: string, revision?: number) =>
      answer(id, () => orChanged(api.declineProposal(proposal.id, note.trim() || null, revision))),
    editPlan: (id: string, proposal: PortfolioProposalSummary, revision: number, graph: PlanGraph) =>
      answer(id, () => orChanged(api.editProposalGraph(proposal.id, revision, graph))),
    savePlaybook: (id: string, proposal: PortfolioProposalSummary, revision: number, name: string) =>
      answer(id, () => orChanged(api.savePlaybook(name.trim(), proposal.id, revision))),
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
