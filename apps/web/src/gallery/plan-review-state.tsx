import { useState } from "react";
import type { NoteAnchor, PlanNote } from "../plan-notes";
import type { PlanAnswer } from "../ui/cards/plan-answer-line";
import { PlanReview } from "../ui/cards/plan-review";
import { noop } from "./fixtures";
import { PlanDocumentFixture } from "./plan-document-fixture";
import { StateTile } from "./state-tile";

type PlanReviewStateProps = {
  detail: string;
  isServed?: boolean;
  notes?: readonly PlanNote[];
  marked?: NoteAnchor;
  target?: string;
  boundary?: string;
  answer?: PlanAnswer;
  isDeclining?: boolean;
};

export function PlanReviewState({ detail, isServed = true, notes = [], marked, target, boundary, answer, isDeclining = false }: PlanReviewStateProps) {
  const [declineNote, setDeclineNote] = useState<string | null>(isDeclining ? "Two retries are enough" : null);
  return (
    <StateTile isBare icon="inbox" name="Command Center" detail={detail}>
      <PlanReview
        persona="ceo"
        asker="The CEO proposes this plan"
        title="Checkout retry"
        document={<PlanDocumentFixture marked={marked ?? null} />}
        notes={{
          isServed,
          items: notes,
          target: target ?? null,
          draft: "",
          onDraftChange: noop,
          onAdd: noop,
          onDictate: null,
          onFocus: noop,
          onShow: noop,
          onEdit: noop,
          onRemove: noop,
          onSend: noop,
        }}
        boundary={boundary}
        answer={answer}
        decline={{ note: declineNote, onNoteChange: setDeclineNote, onConfirm: noop }}
        onApprove={noop}
      />
    </StateTile>
  );
}
