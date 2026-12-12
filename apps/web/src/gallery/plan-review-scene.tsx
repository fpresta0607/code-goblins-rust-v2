import { useState } from "react";
import { Icon } from "../Icon";
import { isAnsweredOnly, planMarks, withAnswer, type NoteAnchor, type PlanNote } from "../plan-notes";
import { PlanReview } from "../ui/cards/plan-review";
import { Tile } from "../ui/tile";
import { Wall } from "../ui/wall";
import { AppWindow } from "./app-window";
import { PLAN_NOTES, PLAN_QUESTION } from "./card-fixtures";
import { CommandCenterKeycap } from "./command-center-keycap";
import { CrewSidebar } from "./crew-sidebar";
import { noop } from "./fixtures";
import { PlanDocumentFixture } from "./plan-document-fixture";
import { WorkChat } from "./work-chat";

export function PlanReviewScene() {
  const [notes, setNotes] = useState<readonly PlanNote[]>(PLAN_NOTES);
  const [pending, setPending] = useState<{ anchor: NoteAnchor; target: string } | null>(null);
  const [focusedId, setFocusedId] = useState<number | null>(1);
  const [draft, setDraft] = useState("");
  const [declineNote, setDeclineNote] = useState<string | null>(null);
  return (
    <AppWindow title="Review a plan" isCollapsed>
      <div className="hidden lg:contents">
        <CrewSidebar isCollapsed openIds={["ceo"]} commandCenterCount={1} />
      </div>
      <div className="relative isolate grid min-h-0 min-w-0 grid-cols-1 lg:grid-work-tiled">
        <Wall scene="working" isVeiled />
        <div className="hidden min-h-0 min-w-0 lg:grid">
          <WorkChat
            prompt="Plan the checkout retry before anyone builds it."
            reply="I wrote the plan. It changes how failed charges are handled, so I want your eyes on it first."
          >
            <CommandCenterKeycap />
          </WorkChat>
        </div>
        <div className="grid min-h-0 min-w-0 lg:border-l lg:border-divider">
          <Tile lead={<Icon name="inbox" />} name="Command Center" detail="plan review" onNewTile={noop} onClose={noop}>
            <PlanReview
              persona="ceo"
              asker="The CEO proposes this plan"
              title="Checkout retry"
              proposer="CEO"
              document={
                <PlanDocumentFixture
                  marks={planMarks(notes, pending?.anchor ?? null, focusedId)}
                  answerId={notes.flatMap(({ anchor }) => (anchor.kind === "question" ? [anchor.option_id] : [])).at(0) ?? null}
                  onPick={(anchor, target) => setPending({ anchor, target })}
                  onAnswer={(option) => setNotes((current) => withAnswer(current, PLAN_QUESTION, option))}
                  onGoToNote={noop}
                />
              }
              notes={{
                isServed: true,
                items: notes,
                target: pending?.target ?? null,
                draft,
                hasPictures: true,
                isAnsweredOnly: isAnsweredOnly([PLAN_QUESTION], notes),
                onDraftChange: setDraft,
                onAdd: () => {
                  if (!pending) return;
                  setNotes((current) => [...current, { id: (current.at(-1)?.id ?? 0) + 1, ...pending, text: draft.trim() }]);
                  setPending(null);
                  setDraft("");
                },
                onDictate: noop,
                onFocus: setFocusedId,
                onShow: noop,
                onEdit: (id, text) => setNotes((current) => current.map((note) => (note.id === id ? { ...note, text } : note))),
                onRemove: (id) => setNotes((current) => current.filter((note) => note.id !== id)),
                onSend: noop,
              }}
              decline={{ note: declineNote, onNoteChange: setDeclineNote, onConfirm: noop }}
              onApprove={noop}
            />
          </Tile>
        </div>
      </div>
    </AppWindow>
  );
}
