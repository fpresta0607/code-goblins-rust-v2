import { useEffect, useMemo, useRef, useState } from "react";
import { buildDecisionQueue, cardPosition, commandCenterCards, type Decision } from "./decision-queue";
import type { OperationIntents } from "./operation-intents";
import { errorMessage, usePolled } from "./use-polled";
import type { AcpPermission, Approval, OwnerDecision, OwnerQuestion, PortfolioProposalSummary, WorkspaceClient } from "./workspace-api";

const POLL_INTERVAL_MS = 2500;
const NO_PROPOSALS: readonly PortfolioProposalSummary[] = [];

/** Everything waiting on the owner, read from the controller, and the calls
 * that answer it. An answer is sent once; the card leaves when the controller
 * stops reporting it, not when the request returns. */
export function useDecisions(api: WorkspaceClient, intents: OperationIntents) {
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
  const [failure, setFailure] = useState<{ id: string; message: string } | null>(null);
  const isInFlight = useRef(false);
  const { value, refresh } = sources;
  const queue: readonly Decision[] = useMemo(() => (value ? buildDecisionQueue(value, Date.now()) : []), [value]);

  // A card the owner is looking at is pinned by its ID: one arriving ahead of it must not slide under a pending click.
  const [pinnedId, setPinnedId] = useState<string | null>(null);
  const lastPosition = useRef(0);
  const cards = commandCenterCards(queue, value?.proposals ?? NO_PROPOSALS, pinnedId, lastPosition.current);
  const position = cardPosition(cards, pinnedId, lastPosition.current);
  const current = cards.at(position);
  useEffect(() => {
    lastPosition.current = position;
  }, [position]);

  /** Resolves to whether the controller accepted the answer. */
  const answer = async (id: string, send: () => Promise<unknown>): Promise<boolean> => {
    if (isInFlight.current) return false;
    isInFlight.current = true;
    setBusyId(id);
    setFailure(null);
    try {
      await send();
      return true;
    } catch (error) {
      setFailure({ id, message: errorMessage(error) });
      return false;
    } finally {
      isInFlight.current = false;
      setBusyId(null);
      refresh();
    }
  };

  return {
    /** Everything still waiting on the owner. */
    queue,
    /** The cards the Command Center pages through: the queue, and the plan on screen after its answer. */
    cards,
    position,
    current,
    pinCard: setPinnedId,
    showCard: (next: number) => setPinnedId(cards.at(next)?.id ?? null),
    isLoading: sources.isLoading,
    error: sources.error,
    busyId,
    failure,
    answerQuestion: (id: string, question: OwnerQuestion, decision: OwnerDecision) => answer(id, () => api.answerQuestion(question, decision)),
    decidePermission: (id: string, permission: AcpPermission, optionIndex: number | null) => answer(id, () => api.decideAcpPermission(permission, optionIndex)),
    decideApproval: (id: string, approval: Approval, isApproved: boolean) => answer(id, () => api.decideApproval(approval, isApproved)),
    /** The engine records the approval, admits the stored plan and tells the CEO. */
    approvePlan: (id: string, proposal: PortfolioProposalSummary) => answer(id, () => api.approveProposal(proposal.id)),
    /** The engine records the decline with its note and tells the CEO. Nothing is admitted. */
    declinePlan: (id: string, proposal: PortfolioProposalSummary, note: string) => answer(id, () => api.declineProposal(proposal.id, note.trim() || null)),
    sendPlanNotes: (id: string, proposal: PortfolioProposalSummary, text: string) =>
      answer(id, async () => {
        const scope = `plan-notes:${proposal.id}`;
        await api.enqueueMessage(proposal.chat_id, { id: intents.operation(scope, { text }), text });
        intents.complete(scope);
      }),
  };
}

export type Decisions = ReturnType<typeof useDecisions>;
