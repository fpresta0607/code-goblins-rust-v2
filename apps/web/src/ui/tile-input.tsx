import type { KeyboardEvent } from "react";
import { IconButton } from "./icon-button";
import { GlyphKey } from "./glyph-key";
import { sendKeyKind } from "./send-key-kind";

type TileInputProps = {
  draft: string;
  placeholder: string;
  canSend?: boolean;
  onDraftChange: (draft: string) => void;
  onAttach?: () => void;
  onPause?: () => void;
  onSend: () => void;
  onStop?: () => void;
};

export function TileInput({ draft, placeholder, canSend = true, onDraftChange, onAttach, onPause, onSend, onStop }: TileInputProps) {
  const keyKind = sendKeyKind(draft, onStop !== undefined);
  const handleKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter" && !event.nativeEvent.isComposing) {
      event.preventDefault();
      if (canSend) onSend();
    } else if (event.key === "Escape" && onStop) {
      event.preventDefault();
      onStop();
    }
  };
  return (
    <div className="field-frame mx-4 mb-4 flex items-center gap-1 rounded-control bg-sunk p-1">
      <IconButton icon="attach" label="Attach" disabled={!onAttach} onClick={onAttach} />
      <input
        aria-label={placeholder}
        value={draft}
        placeholder={placeholder}
        onChange={(event) => onDraftChange(event.target.value)}
        onKeyDown={handleKeyDown}
        className="min-w-0 flex-1 bg-transparent px-1 text-text placeholder:text-muted"
      />
      {onPause && <IconButton icon="pause" label="Pause" onClick={onPause} />}
      <GlyphKey glyph={keyKind} label={keyKind === "stop" ? "Stop" : "Send"} disabled={keyKind === "send" && !canSend} onClick={keyKind === "stop" ? onStop : onSend} />
    </div>
  );
}
