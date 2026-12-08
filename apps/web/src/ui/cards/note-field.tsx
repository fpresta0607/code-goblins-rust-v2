import { IconButton } from "../icon-button";

type NoteFieldProps = {
  draft: string;
  /** What the field is for. Defaults to adding a note. */
  label?: string;
  onDraftChange: (draft: string) => void;
  onSubmit: () => void;
  onDictate?: () => void;
};

export function NoteField({ draft, label = "Add a note", onDraftChange, onSubmit, onDictate }: NoteFieldProps) {
  return (
    <div className="field-frame flex items-center gap-1 rounded-control bg-sunk p-1">
      <input
        aria-label={label}
        placeholder={label}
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
