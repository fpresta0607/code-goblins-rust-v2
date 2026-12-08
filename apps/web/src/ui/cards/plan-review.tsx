import type { ReactNode } from "react";
import { Goblin } from "../goblin";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { NoteField } from "./note-field";
import { Pin } from "./pin";

export type PlanNote = { target: string; text: string };

type PlanReviewProps = {
  persona: string;
  asker: string;
  title: string;
  document: ReactNode;
  notes: readonly PlanNote[];
  draft: string;
  isBusy?: boolean;
  onDraftChange: (draft: string) => void;
  onAddNote: () => void;
  onDictate?: () => void;
  onApprove: () => void;
  onSendNotes: () => void;
};

export function PlanReview({
  persona,
  asker,
  title,
  document,
  notes,
  draft,
  isBusy = false,
  onDraftChange,
  onAddNote,
  onDictate,
  onApprove,
  onSendNotes,
}: PlanReviewProps) {
  return (
    <div className="grid grid-review h-full min-h-0">
      <article className="grid min-h-0 content-start gap-4 overflow-auto px-6 pt-2 pb-6 text-md leading-relaxed">
        <div className="flex items-center gap-2 text-sm leading-normal">
          <Goblin persona={persona} state="waiting" size="sm" />
          <span className="font-semibold">{asker}</span>
        </div>
        <h3 className="text-lg font-semibold">{title}</h3>
        {document}
      </article>
      <aside aria-label="Your notes" className="flex min-h-0 flex-col gap-3 overflow-auto border-l border-divider px-3 pt-2 pb-4">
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
        <NoteField draft={draft} onDraftChange={onDraftChange} onSubmit={onAddNote} onDictate={onDictate} />
        <CardFoot>
          <TextButton disabled={isBusy} onClick={onApprove}>
            Approve
          </TextButton>
          <span className="flex-1" />
          <Keycap icon="send" disabled={isBusy || notes.length === 0} onClick={onSendNotes}>
            Send notes
          </Keycap>
        </CardFoot>
      </aside>
    </div>
  );
}
