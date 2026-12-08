import { useState } from "react";
import { PlanReview, type PlanAnswer } from "../ui/cards/plan-review";
import { PLAN_NOTES } from "./card-fixtures";
import { noop } from "./fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

function PlanReviewState({ detail, answer, isDeclining = false }: { detail: string; answer?: PlanAnswer; isDeclining?: boolean }) {
  const [declineNote, setDeclineNote] = useState<string | null>(isDeclining ? "Two retries are enough" : null);
  return (
    <StateTile isBare icon="inbox" name="Command Center" detail={detail}>
      <PlanReview
        persona="planner"
        asker="Sage asks you to review this plan"
        title="Checkout retry"
        document={<p>Retry a failed charge up to three times with a growing delay, then hand the order to support.</p>}
        notes={PLAN_NOTES.slice(0, 1)}
        draft=""
        answer={answer}
        decline={{ note: declineNote, onNoteChange: setDeclineNote, onConfirm: noop }}
        onDraftChange={noop}
        onAddNote={noop}
        onApprove={noop}
        onSendNotes={noop}
      />
    </StateTile>
  );
}

/** The plan review in a narrow tile, where the notes sit under the plan, in each state its answer can take. */
export function PlanReviewStates() {
  return (
    <StateGrid title="Plan review: waiting, declining and answered">
      <PlanReviewState detail="waiting" />
      <PlanReviewState detail="declining" isDeclining />
      <PlanReviewState detail="approved" answer={{ state: "approved" }} />
      <PlanReviewState detail="declined" answer={{ state: "declined", note: "Two retries are enough. The bank blocks the third." }} />
    </StateGrid>
  );
}
