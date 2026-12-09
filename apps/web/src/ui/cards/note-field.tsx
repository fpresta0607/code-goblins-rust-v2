import type { Ref } from "react";
import type { DictationPhase } from "../../dictation";
import { isTooLong } from "../../plan-notes";
import { IconButton } from "../icon-button";

type NoteFieldProps = {
  draft: string;
  label?: string;
  target?: string;
  submitLabel?: string;
  maxBytes?: number;
  autoFocus?: boolean;
  ref?: Ref<HTMLInputElement>;
  onDraftChange: (draft: string) => void;
  onSubmit: () => void;
  onCancel?: () => void;
  onDictate?: () => void;
  dictationPhase?: DictationPhase;
};

export function NoteField({ draft, label = "Add a note", target, submitLabel, maxBytes, autoFocus, ref, onDraftChange, onSubmit, onCancel, onDictate, dictationPhase = "idle" }: NoteFieldProps) {
  const isListening = dictationPhase === "starting" || dictationPhase === "listening";
  const isOverLimit = maxBytes !== undefined && isTooLong(draft, maxBytes);
  const canSubmit = draft.trim() !== "" && !isOverLimit;
  return (
    <div className="grid gap-1">
      <div className="field-frame grid gap-1 rounded-control bg-sunk p-1">
        {target && (
          <span aria-live="polite" className="px-2 pt-1 text-xs text-muted wrap-anywhere">
            On {target}
          </span>
        )}
        <div className="flex items-center gap-1">
          <input
            ref={ref}
            aria-label={label}
            aria-invalid={isOverLimit || undefined}
            placeholder={label}
            value={draft}
            autoFocus={autoFocus}
            onChange={(event) => onDraftChange(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && canSubmit) {
                event.preventDefault();
                onSubmit();
              }
              if (event.key === "Escape" && onCancel) {
                event.preventDefault();
                onCancel();
              }
            }}
            className="min-w-0 flex-1 bg-transparent px-2 text-text placeholder:text-muted"
          />
          <IconButton icon={isListening ? "stop-circle" : "mic"} label="Dictate" aria-pressed={isListening} disabled={!onDictate || dictationPhase === "transcribing"} onClick={onDictate} />
          {submitLabel && <IconButton isStrong icon="next" label={submitLabel} disabled={!canSubmit} onClick={onSubmit} />}
        </div>
      </div>
      {isOverLimit && (
        <p role="alert" className="text-sm text-danger">
          That note is too long
        </p>
      )}
    </div>
  );
}
