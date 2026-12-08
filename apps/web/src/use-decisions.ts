import { useMemo, useRef, useState } from "react";
import { buildDecisionQueue, type Decision } from "./decision-queue";
import type { OperationIntents } from "./operation-intents";
import { errorMessage, usePolled } from "./use-polled";
import type { AcpPermission, Approval, OwnerDecision, OwnerQuestion, PortfolioProposalSummary, WorkspaceClient } from "./workspace-api";

const POLL_INTERVAL_MS = 2500;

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
    queue,
    isLoading: sources.isLoading,
    error: sources.error,
    busyId,
    failure,
    answerQuestion: (id: string, question: OwnerQuestion, decision: OwnerDecision) => answer(id, () => api.answerQuestion(question, decision)),
    decidePermission: (id: string, permission: AcpPermission, optionIndex: number | null) => answer(id, () => api.decideAcpPermission(permission, optionIndex)),
    decideApproval: (id: string, approval: Approval, isApproved: boolean) => answer(id, () => api.decideApproval(approval, isApproved)),
    approvePlan: (id: string, proposal: PortfolioProposalSummary) =>
      answer(id, async () => {
        const { spec } = await api.portfolioProposal(proposal.id);
        await api.submitPortfolioPlan(spec);
      }),
    sendPlanNotes: (id: string, proposal: PortfolioProposalSummary, text: string) =>
      answer(id, async () => {
        const scope = `plan-notes:${proposal.id}`;
        await api.enqueueMessage(proposal.chat_id, { id: intents.operation(scope, { text }), text });
        intents.complete(scope);
      }),
  };
}

export type Decisions = ReturnType<typeof useDecisions>;
