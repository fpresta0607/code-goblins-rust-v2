import { IconButton } from "../icon-button";

type NoteFieldProps = {
  draft: string;
  onDraftChange: (draft: string) => void;
  onSubmit: () => void;
  onDictate?: () => void;
};

export function NoteField({ draft, onDraftChange, onSubmit, onDictate }: NoteFieldProps) {
  return (
    <div className="field-frame flex items-center gap-1 rounded-control bg-sunk p-1">
      <input
        aria-label="Add a note"
        placeholder="Add a note"
        value={draft}
        onChange={(event) => onDraftChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter" && draft.trim()) onSubmit();
        }}
        className="min-w-0 flex-1 bg-transparent px-2 text-text placeholder:text-muted"
      />
      <IconButton icon="mic" label="Dictate" disabled={!onDictate} onClick={onDictate} />
    </div>
  );
}
