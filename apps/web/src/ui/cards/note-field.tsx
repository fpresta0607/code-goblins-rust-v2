import type { Ref } from "react";
import type { DictationPhase } from "../../dictation";
import { isTooLong } from "../../plan-notes";
import { IconButton } from "../icon-button";

type NoteFieldProps = {
  draft: string;
  label?: string;
  maxBytes?: number;
  autoFocus?: boolean;
  ref?: Ref<HTMLInputElement>;
  onDraftChange: (draft: string) => void;
  onSubmit: () => void;
  onCancel?: () => void;
  onDictate?: () => void;
  dictationPhase?: DictationPhase;
};

export function NoteField({ draft, label = "Add a note", maxBytes, autoFocus, ref, onDraftChange, onSubmit, onCancel, onDictate, dictationPhase = "idle" }: NoteFieldProps) {
  const isListening = dictationPhase === "starting" || dictationPhase === "listening";
  const isOverLimit = maxBytes !== undefined && isTooLong(draft, maxBytes);
  return (
    <div className="grid gap-1">
      <div className="field-frame flex items-center gap-1 rounded-control bg-sunk p-1">
        <input
          ref={ref}
          aria-label={label}
          aria-invalid={isOverLimit || undefined}
          placeholder={label}
          value={draft}
          autoFocus={autoFocus}
          onChange={(event) => onDraftChange(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && draft.trim() && !isOverLimit) onSubmit();
            if (event.key === "Escape" && onCancel) {
              event.preventDefault();
              onCancel();
            }
          }}
          className="min-w-0 flex-1 bg-transparent px-2 text-text placeholder:text-muted"
        />
        <IconButton icon={isListening ? "stop-circle" : "mic"} label="Dictate" aria-pressed={isListening} disabled={!onDictate || dictationPhase === "transcribing"} onClick={onDictate} />
      </div>
      {isOverLimit && (
        <p role="alert" className="text-sm text-danger">
          That note is too long
        </p>
      )}
    </div>
  );
}
