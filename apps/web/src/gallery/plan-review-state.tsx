import { useState } from "react";
import { isAnsweredOnly, type NoteAnchor, type PlanNote } from "../plan-notes";
import type { PlanAnswer } from "../ui/cards/plan-answer-line";
import { PlanReview } from "../ui/cards/plan-review";
import { PLAN_QUESTION } from "./card-fixtures";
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

const answerOf = (notes: readonly PlanNote[]) => notes.flatMap(({ anchor }) => (anchor.kind === "question" ? [anchor.option_id] : [])).at(0);

export function PlanReviewState({ detail, isServed = true, notes = [], marked, target, boundary, answer, isDeclining = false }: PlanReviewStateProps) {
  const [declineNote, setDeclineNote] = useState<string | null>(isDeclining ? "Two retries are enough" : null);
  return (
    <StateTile isBare icon="inbox" name="Command Center" detail={detail}>
      <PlanReview
        persona="ceo"
        asker="The CEO proposes this plan"
        title="Checkout retry"
        proposer="CEO"
        document={<PlanDocumentFixture marked={marked ?? null} answerId={answerOf(notes) ?? null} />}
        notes={{
          isServed,
          items: notes,
          target: target ?? null,
          draft: "",
          hasPictures: true,
          isAnsweredOnly: isAnsweredOnly([PLAN_QUESTION], notes),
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
