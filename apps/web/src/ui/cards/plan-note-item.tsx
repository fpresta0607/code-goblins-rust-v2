import { useRef, useState } from "react";
import { flushSync } from "react-dom";
import { NOTE_MAX_BYTES } from "../../plan-notes";
import { IconButton } from "../icon-button";
import { RemoveButton } from "../remove-button";
import { NoteField } from "./note-field";
import { Pin } from "./pin";

type PlanNoteItemProps = {
  number: number;
  target: string;
  text: string;
  onShow: () => void;
  onFocusChange: (isFocused: boolean) => void;
  onEdit?: (text: string) => void;
  onRemove?: () => void;
  onDictate?: () => void;
};

export function PlanNoteItem({ number, target, text, onShow, onFocusChange, onEdit, onRemove, onDictate }: PlanNoteItemProps) {
  const [draft, setDraft] = useState<string | null>(null);
  const showRef = useRef<HTMLButtonElement>(null);
  const finishEditing = () => {
    flushSync(() => setDraft(null));
    showRef.current?.focus();
  };
  return (
    <li
      onFocus={() => onFocusChange(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) onFocusChange(false);
      }}
      className="flex items-start gap-1"
    >
      {draft === null ? (
        <>
          <button ref={showRef} type="button" onClick={onShow} className="-ml-1 flex min-w-0 flex-1 items-start gap-2 rounded-control p-1 text-left transition-colors hover:bg-tint focus:bg-tint motion-reduce:transition-none">
            <Pin number={number} className="mt-1" />
            <span className="min-w-0 wrap-anywhere">
              <span className="block text-xs text-muted">{target}</span>
              <span>{text}</span>
            </span>
          </button>
          {onEdit && <IconButton icon="edit" label={`Edit note ${number}`} onClick={() => setDraft(text)} />}
          {onRemove && <RemoveButton label={`Remove note ${number}`} onRemove={onRemove} />}
        </>
      ) : (
        <div className="grid min-w-0 flex-1 gap-1">
          <span className="text-xs text-muted wrap-anywhere">{target}</span>
          <NoteField
            autoFocus
            label={`Note ${number}`}
            draft={draft}
            maxBytes={NOTE_MAX_BYTES}
            onDraftChange={setDraft}
            onSubmit={() => {
              onEdit?.(draft.trim());
              finishEditing();
            }}
            onCancel={finishEditing}
            onDictate={onDictate}
          />
        </div>
      )}
    </li>
  );
}
