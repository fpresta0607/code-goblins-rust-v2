import type { KeyboardEvent } from "react";
import { isModeShortcut, nextMode, type ComposerMode } from "./composer-mode";
import { IconButton } from "./icon-button";
import { joinClasses } from "./join-classes";
import { Keycap } from "./keycap";
import { ModeButton } from "./mode-button";
import { GlyphKey } from "./glyph-key";
import { sendKeyKind } from "./send-key-kind";

type ComposerProps = {
  variant: "hero" | "dock";
  mode: ComposerMode;
  draft: string;
  placeholder: string;
  canSend?: boolean;
  onDraftChange: (draft: string) => void;
  onModeChange: (mode: ComposerMode) => void;
  onAttach?: () => void;
  onDictate?: () => void;
  onSend: () => void;
  onStop?: () => void;
};

export function Composer({ variant, mode, draft, placeholder, canSend = true, onDraftChange, onModeChange, onAttach, onDictate, onSend, onStop }: ComposerProps) {
  const isHero = variant === "hero";
  const keyKind = sendKeyKind(draft, onStop !== undefined);
  const switchMode = () => onModeChange(nextMode(mode));
  const handleKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (isModeShortcut(event)) {
      event.preventDefault();
      switchMode();
    } else if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      if (canSend) onSend();
    } else if (event.key === "Escape" && onStop) {
      event.preventDefault();
      onStop();
    }
  };
  const field = (
    <textarea
      aria-label={placeholder}
      value={draft}
      placeholder={placeholder}
      rows={1}
      onChange={(event) => onDraftChange(event.target.value)}
      onKeyDown={handleKeyDown}
      className={joinClasses(
        "block field-sizing-content max-h-portrait-hero w-full resize-none bg-transparent p-1 text-text outline-none placeholder:text-muted",
        isHero ? "min-h-composer-input text-lg" : "flex-1 text-md",
      )}
    />
  );

  if (!isHero) {
    return (
      <div
        data-mode={mode}
        className={joinClasses("flex items-center gap-1 rounded-surface border-2 bg-surface p-2", mode === "away" ? "border-waiting" : "border-edge")}
      >
        <IconButton isStrong icon="attach" label="Attach" disabled={!onAttach} onClick={onAttach} />
        {field}
        <IconButton isStrong icon="mic" label="Dictate" disabled={!onDictate} onClick={onDictate} />
        <GlyphKey glyph={keyKind} label={keyKind === "stop" ? "Stop" : "Send"} disabled={keyKind === "send" && !canSend} onClick={keyKind === "stop" ? onStop : onSend} />
      </div>
    );
  }

  return (
    <div
      data-mode={mode}
      className={joinClasses(
        "grid w-composer max-w-full gap-2 rounded-surface border-2 px-4 pt-4 pb-3",
        mode === "away" ? "composer-hero-away" : "composer-hero",
      )}
    >
      {field}
      <div className="flex items-center gap-2">
        <IconButton isLarge isStrong icon="attach" label="Attach" disabled={!onAttach} onClick={onAttach} />
        <ModeButton isLarge mode={mode} onClick={switchMode} />
        <span className="flex-1" />
        <IconButton isLarge isStrong icon="mic" label="Dictate" disabled={!onDictate} onClick={onDictate} />
        <Keycap isLarge icon="send" disabled={!canSend} onClick={onSend}>
          Send
        </Keycap>
      </div>
    </div>
  );
}
