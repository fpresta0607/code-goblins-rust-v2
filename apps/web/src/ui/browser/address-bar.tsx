import { IconButton } from "../icon-button";
import { StateLine } from "../state-line";
import { TextField } from "../text-field";

type AddressBarProps = {
  draft: string;
  refusal: string | null;
  onDraftChange: (draft: string) => void;
  onOpen: () => void;
};

export function AddressBar({ draft, refusal, onDraftChange, onOpen }: AddressBarProps) {
  return (
    <div data-feature="browser-control" className="grid flex-none gap-1 px-4 pb-2">
      <div className="flex items-center gap-2">
        <div className="min-w-0 flex-1">
          <TextField icon="globe" label="Address" value={draft} onChange={onDraftChange} onEnter={onOpen} />
        </div>
        <IconButton icon="next" label="Open" disabled={draft.trim() === ""} onClick={onOpen} />
      </div>
      {refusal && <StateLine kind="error" text={refusal} />}
    </div>
  );
}
