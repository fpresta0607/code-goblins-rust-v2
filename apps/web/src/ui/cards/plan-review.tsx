import { useRef, type ReactNode, type Ref } from "react";
import type { DictationPhase } from "../../dictation";
import { MAX_PLAN_NOTES, NOTE_MAX_BYTES, primaryAction, sendLabel, type PlanNote } from "../../plan-notes";
import { Goblin } from "../goblin";
import { PLAN_REVIEW } from "../help/help-content";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { NoteField } from "./note-field";
import { PlanAnswerLine, type PlanAnswer } from "./plan-answer-line";
import { PlanNoteItem } from "./plan-note-item";
import { PlanReviewFoot } from "./plan-review-foot";

export type PlanDecline = {
  note: string | null;
  onNoteChange: (note: string | null) => void;
  onConfirm: () => void;
};

export type PlanNotesControls = {
  isServed: boolean;
  items: readonly PlanNote[];
  target: string | null;
  draft: string;
  hasPictures: boolean;
  isAnsweredOnly: boolean;
  fieldRef?: Ref<HTMLInputElement>;
  onDraftChange: (draft: string) => void;
  onAdd: () => void;
  onDictate: (() => void) | null;
  dictationPhase?: DictationPhase;
  dictationLine?: ReactNode;
  onFocus: (id: number | null) => void;
  onShow: (id: number) => void;
  onEdit: (id: number, text: string) => void;
  onRemove: (id: number) => void;
  onSend: () => void;
};

type PlanReviewProps = {
  persona: string;
  asker: string;
  title: string;
  proposer: string;
  document: ReactNode;
  notes: PlanNotesControls;
  boundary?: string;
  isBusy?: boolean;
  decline?: PlanDecline;
  answer?: PlanAnswer;
  onApprove: () => void;
};

export function PlanReview({ persona, asker, title, proposer, document, notes, boundary, isBusy = false, decline, answer, onApprove }: PlanReviewProps) {
  const notesRef = useRef<HTMLElement>(null);
  const declineNote = decline?.note ?? null;
  const isEditable = notes.isServed && !answer;
  const onDictate = notes.onDictate ?? undefined;
  const isSending = primaryAction(notes.isServed, notes.items.length) === "send";
  const remarkCount = notes.items.filter((note) => note.anchor.kind !== "question").length;
  return (
    <div className="@container h-full min-h-0 overflow-auto">
      <div className="grid grid-cols-1 @2xl:grid-review @2xl:h-full @2xl:min-h-0">
        <article className="grid content-start gap-4 px-6 pt-2 pb-6 text-md leading-relaxed @2xl:min-h-0 @2xl:overflow-auto">
          <div className="flex flex-wrap items-center gap-2 text-sm leading-normal">
            <Goblin persona={persona} state={answer ? "idle" : "waiting"} size="sm" />
            <span className="font-semibold">{asker}</span>
            <span className="flex-1" />
            <span className="@2xl:hidden">
              <TextButton
                onClick={() => {
                  notesRef.current?.scrollIntoView({ block: "start" });
                  notesRef.current?.focus({ preventScroll: true });
                }}
              >
                Your notes {notes.items.length}
              </TextButton>
            </span>
          </div>
          <h3 className="text-lg font-semibold">{title}</h3>
          {document}
        </article>
        <aside
          ref={notesRef}
          tabIndex={-1}
          data-feature="plan-notes"
          aria-label="Your notes"
          className="flex flex-col gap-3 border-t border-divider px-6 pt-4 pb-6 outline-none @2xl:min-h-0 @2xl:overflow-auto @2xl:border-t-0 @2xl:border-l @2xl:px-3 @2xl:pt-2 @2xl:pb-4"
        >
          {(isEditable || notes.items.length > 0) && (
            <>
              <div className="grid gap-1">
                <span className="flex gap-2 text-sm font-semibold">
                  Your notes
                  <span className="font-normal text-muted">{notes.items.length}</span>
                </span>
                {isEditable && <span className="text-sm text-muted">{PLAN_REVIEW.intro(proposer)}</span>}
              </div>
              {notes.items.length > 0 && (
                <ol className="grid content-start gap-3">
                  {notes.items.map((note, index) => (
                    <PlanNoteItem
                      key={note.id}
                      number={index + 1}
                      target={note.target}
                      text={note.text}
                      onShow={() => notes.onShow(note.id)}
                      onFocusChange={(isFocused) => notes.onFocus(isFocused ? note.id : null)}
                      onEdit={isEditable && note.anchor.kind !== "question" ? (text) => notes.onEdit(note.id, text) : undefined}
                      onRemove={isEditable ? () => notes.onRemove(note.id) : undefined}
                    />
                  ))}
                </ol>
              )}
            </>
          )}
          {answer && <PlanAnswerLine answer={answer} />}
          {!answer && decline && declineNote !== null && (
            <>
              <NoteField label="Decline note" draft={declineNote} onDraftChange={decline.onNoteChange} onSubmit={decline.onConfirm} />
              <CardFoot>
                <TextButton disabled={isBusy} onClick={() => decline.onNoteChange(null)}>
                  Back
                </TextButton>
                <span className="flex-1" />
                <Keycap icon="close" disabled={isBusy} onClick={decline.onConfirm} aria-description={PLAN_REVIEW.decline(proposer)}>
                  Decline plan
                </Keycap>
              </CardFoot>
              <p aria-hidden="true" className="text-sm text-muted">
                {PLAN_REVIEW.decline(proposer)}
              </p>
            </>
          )}
          {!answer && declineNote === null && (
            <>
              {boundary && (
                <p role="status" className="text-sm text-muted">
                  {boundary}
                </p>
              )}
              {notes.isServed && !boundary && (
                <>
                  {notes.target === null ? (
                    <p className="text-sm text-muted">{notes.hasPictures ? PLAN_REVIEW.howToMark : PLAN_REVIEW.howToMarkWithoutPictures}</p>
                  ) : remarkCount < MAX_PLAN_NOTES ? (
                    <NoteField
                      ref={notes.fieldRef}
                      target={notes.target}
                      submitLabel="Add note"
                      draft={notes.draft}
                      maxBytes={NOTE_MAX_BYTES}
                      onDraftChange={notes.onDraftChange}
                      onSubmit={notes.onAdd}
                      onDictate={onDictate}
                      dictationPhase={notes.dictationPhase}
                    />
                  ) : (
                    <p className="text-sm text-muted">{MAX_PLAN_NOTES} notes at most</p>
                  )}
                  {notes.dictationLine}
                  {notes.isAnsweredOnly && <p className="text-sm text-muted">{PLAN_REVIEW.answeredOnly(proposer)}</p>}
                </>
              )}
              <PlanReviewFoot
                proposer={proposer}
                isBusy={isBusy}
                send={isSending ? { label: sendLabel(notes.items, proposer), isDisabled: boundary !== undefined, onSend: notes.onSend } : null}
                onApprove={onApprove}
                onDecline={decline && (() => decline.onNoteChange(""))}
              />
            </>
          )}
        </aside>
      </div>
    </div>
  );
}
