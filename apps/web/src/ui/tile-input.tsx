import { IconButton } from "./icon-button";

type TileInputProps = {
  draft: string;
  placeholder: string;
  onDraftChange: (draft: string) => void;
  onAttach: () => void;
  onPause: () => void;
  onSend: () => void;
};

export function TileInput({ draft, placeholder, onDraftChange, onAttach, onPause, onSend }: TileInputProps) {
  return (
    <div className="mx-4 mb-4 flex items-center gap-1 rounded-control bg-sunk p-1">
      <IconButton icon="attach" label="Attach" onClick={onAttach} />
      <input
        aria-label={placeholder}
        value={draft}
        placeholder={placeholder}
        onChange={(event) => onDraftChange(event.target.value)}
        className="min-w-0 flex-1 bg-transparent px-1 text-text placeholder:text-muted"
      />
      <IconButton icon="pause" label="Pause" onClick={onPause} />
      <IconButton isSend icon="send" label="Send" onClick={onSend} />
    </div>
  );
}
