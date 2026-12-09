import type { ReactNode, Ref } from "react";
import type { DictationPhase } from "../../dictation";
import { MAX_PLAN_NOTES, NOTE_MAX_BYTES, type PlanNote } from "../../plan-notes";
import { Goblin } from "../goblin";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { NoteField } from "./note-field";
import { PlanAnswerLine, type PlanAnswer } from "./plan-answer-line";
import { PlanNoteItem } from "./plan-note-item";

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
  fieldRef?: Ref<HTMLInputElement>;
  onDraftChange: (draft: string) => void;
  onAdd: () => void;
  onDictate?: () => void;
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
  document: ReactNode;
  notes: PlanNotesControls;
  boundary?: string;
  isBusy?: boolean;
  decline?: PlanDecline;
  answer?: PlanAnswer;
  onApprove: () => void;
};

export function PlanReview({ persona, asker, title, document, notes, boundary, isBusy = false, decline, answer, onApprove }: PlanReviewProps) {
  const declineNote = decline?.note ?? null;
  const isEditable = notes.isServed && !answer;
  return (
    <div className="@container h-full min-h-0 overflow-auto">
      <div className="grid grid-cols-1 @2xl:grid-review @2xl:h-full @2xl:min-h-0">
        <article className="grid content-start gap-4 px-6 pt-2 pb-6 text-md leading-relaxed @2xl:min-h-0 @2xl:overflow-auto">
          <div className="flex items-center gap-2 text-sm leading-normal">
            <Goblin persona={persona} state={answer ? "idle" : "waiting"} size="sm" />
            <span className="font-semibold">{asker}</span>
          </div>
          <h3 className="text-lg font-semibold">{title}</h3>
          {document}
        </article>
        <aside
          data-feature="plan-notes"
          aria-label="Your notes"
          className="flex flex-col gap-3 border-t border-divider px-6 pt-4 pb-6 @2xl:min-h-0 @2xl:overflow-auto @2xl:border-t-0 @2xl:border-l @2xl:px-3 @2xl:pt-2 @2xl:pb-4"
        >
          {(isEditable || notes.items.length > 0) && (
            <>
              <span className="flex gap-2 text-xs text-muted">
                Your notes
                <span>{notes.items.length}</span>
              </span>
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
                      onEdit={isEditable ? (text) => notes.onEdit(note.id, text) : undefined}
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
                <Keycap icon="close" disabled={isBusy} onClick={decline.onConfirm}>
                  Decline
                </Keycap>
              </CardFoot>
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
                <div className="grid gap-1">
                  <span aria-live="polite" className="text-xs text-muted wrap-anywhere">
                    {notes.target ?? "Nothing marked"}
                  </span>
                  {notes.target !== null &&
                    (notes.items.length < MAX_PLAN_NOTES ? (
                      <NoteField
                        ref={notes.fieldRef}
                        draft={notes.draft}
                        maxBytes={NOTE_MAX_BYTES}
                        onDraftChange={notes.onDraftChange}
                        onSubmit={notes.onAdd}
                        onDictate={notes.onDictate}
                        dictationPhase={notes.dictationPhase}
                      />
                    ) : (
                      <p className="text-sm text-muted">{MAX_PLAN_NOTES} notes at most</p>
                    ))}
                  {notes.dictationLine}
                </div>
              )}
              <CardFoot>
                {notes.isServed && (
                  <TextButton disabled={isBusy} onClick={onApprove}>
                    Approve
                  </TextButton>
                )}
                {decline && (
                  <TextButton disabled={isBusy} onClick={() => decline.onNoteChange("")}>
                    Decline
                  </TextButton>
                )}
                <span className="flex-1" />
                {notes.isServed ? (
                  <Keycap icon="send" disabled={isBusy || notes.items.length === 0 || boundary !== undefined} onClick={notes.onSend}>
                    Send notes
                  </Keycap>
                ) : (
                  <Keycap icon="check" disabled={isBusy} onClick={onApprove}>
                    Approve
                  </Keycap>
                )}
              </CardFoot>
            </>
          )}
        </aside>
      </div>
    </div>
  );
}
