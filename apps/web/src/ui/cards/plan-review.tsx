import type { ReactNode } from "react";
import { Icon } from "../../Icon";
import { Goblin } from "../goblin";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { NoteField } from "./note-field";
import { Pin } from "./pin";

export type PlanNote = { target: string; text: string };

/** Declining a plan. The note is null until the owner asks to decline, then it is what they have typed. */
export type PlanDecline = {
  note: string | null;
  onNoteChange: (note: string | null) => void;
  onConfirm: () => void;
};

/** The answer already recorded for a plan. */
export type PlanAnswer = { state: "approved" | "declined"; note?: string };

type PlanReviewProps = {
  persona: string;
  asker: string;
  title: string;
  document: ReactNode;
  notes: readonly PlanNote[];
  draft: string;
  isBusy?: boolean;
  /** Offers Decline, with a short note. */
  decline?: PlanDecline;
  /** Shows the recorded answer in place of the actions. */
  answer?: PlanAnswer;
  onDraftChange: (draft: string) => void;
  onAddNote: () => void;
  onDictate?: () => void;
  onApprove: () => void;
  onSendNotes: () => void;
};

/** A plan with the owner's notes beside it. In a narrow tile the notes sit under the plan. */
export function PlanReview({
  persona,
  asker,
  title,
  document,
  notes,
  draft,
  isBusy = false,
  decline,
  answer,
  onDraftChange,
  onAddNote,
  onDictate,
  onApprove,
  onSendNotes,
}: PlanReviewProps) {
  const declineNote = decline?.note ?? null;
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
        <aside aria-label="Your notes" className="flex flex-col gap-3 border-t border-divider px-6 pt-4 pb-6 @2xl:min-h-0 @2xl:overflow-auto @2xl:border-t-0 @2xl:border-l @2xl:px-3 @2xl:pt-2 @2xl:pb-4">
          <span className="flex gap-2 text-xs text-muted">
            Your notes
            <span>{notes.length}</span>
          </span>
          <ol className="grid flex-1 content-start gap-3">
            {notes.map((note, index) => (
              <li key={`${note.target}-${index}`} className="flex items-start gap-2">
                <Pin number={index + 1} className="mt-1" />
                <span>
                  <span className="block text-xs text-muted">{note.target}</span>
                  {note.text}
                </span>
              </li>
            ))}
          </ol>
          {answer && (
            <div role="status" className="grid gap-1">
              <span className={answer.state === "approved" ? "flex items-center gap-2 font-semibold text-working" : "flex items-center gap-2 font-semibold"}>
                <Icon name={answer.state === "approved" ? "check" : "close"} />
                {answer.state === "approved" ? "Approved" : "Declined"}
              </span>
              {answer.note && <span className="wrap-anywhere text-muted">{answer.note}</span>}
            </div>
          )}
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
              <NoteField draft={draft} onDraftChange={onDraftChange} onSubmit={onAddNote} onDictate={onDictate} />
              <CardFoot>
                <TextButton disabled={isBusy} onClick={onApprove}>
                  Approve
                </TextButton>
                {decline && (
                  <TextButton disabled={isBusy} onClick={() => decline.onNoteChange("")}>
                    Decline
                  </TextButton>
                )}
                <span className="flex-1" />
                <Keycap icon="send" disabled={isBusy || notes.length === 0} onClick={onSendNotes}>
                  Send notes
                </Keycap>
              </CardFoot>
            </>
          )}
        </aside>
      </div>
    </div>
  );
}
