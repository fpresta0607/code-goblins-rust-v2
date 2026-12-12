import { useState } from "react";
import { CardFoot } from "../cards/card-foot";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";

const EDITOR_ROWS = 24;

type FileEditorProps = {
  path: string;
  content: string;
  isBusy: boolean;
  failure?: string;
  onSave: (content: string) => void;
  onCancel: () => void;
};

export function FileEditor({ path, content, isBusy, failure, onSave, onCancel }: FileEditorProps) {
  const [draft, setDraft] = useState(content);
  return (
    <div className="grid gap-2">
      <textarea
        aria-label={`Edit ${path}`}
        value={draft}
        rows={EDITOR_ROWS}
        spellCheck={false}
        autoFocus
        onChange={(event) => setDraft(event.target.value)}
        className="w-full resize-y rounded-control bg-sunk p-3 font-mono text-xs leading-relaxed whitespace-pre-wrap wrap-anywhere text-text"
      />
      {failure && <StateLine kind="error" text={failure} />}
      <CardFoot>
        <TextButton onClick={onCancel}>Cancel</TextButton>
        <TextButton disabled={isBusy || draft === content} onClick={() => onSave(draft)}>
          Save
        </TextButton>
      </CardFoot>
    </div>
  );
}
