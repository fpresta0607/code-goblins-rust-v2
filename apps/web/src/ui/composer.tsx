import { useId, useState, type KeyboardEvent } from "react";
import { isModeShortcut, nextMode, type ComposerMode } from "./composer-mode";
import { IconButton } from "./icon-button";
import { joinClasses } from "./join-classes";
import { Keycap } from "./keycap";
import { ModeButton } from "./mode-button";
import { GlyphKey } from "./glyph-key";
import { sendKeyKind } from "./send-key-kind";
import { SlashMenu, type SlashItem } from "./slash-menu";

/** The skills and commands to list above the field. An empty list shows no menu. */
export type ComposerSlash = { items: readonly SlashItem[]; onPick: (id: string) => void };

type ComposerProps = {
  variant: "hero" | "dock";
  mode: ComposerMode;
  draft: string;
  placeholder: string;
  canSend?: boolean;
  slash?: ComposerSlash;
  onDraftChange: (draft: string) => void;
  onModeChange: (mode: ComposerMode) => void;
  onAttach?: () => void;
  onDictate?: () => void;
  onSend: () => void;
  onStop?: () => void;
};

export function Composer({ variant, mode, draft, placeholder, canSend = true, slash, onDraftChange, onModeChange, onAttach, onDictate, onSend, onStop }: ComposerProps) {
  const menuId = useId();
  const [activeIndex, setActiveIndex] = useState(0);
  // Escape closes the menu for the draft it was pressed on; typing on opens it again.
  const [closedDraft, setClosedDraft] = useState<string | null>(null);
  const items = slash?.items ?? [];
  const isMenuOpen = items.length > 0 && draft !== closedDraft;
  const active = items[Math.min(activeIndex, items.length - 1)];
  const isHero = variant === "hero";
  const keyKind = sendKeyKind(draft, onStop !== undefined);
  const switchMode = () => onModeChange(nextMode(mode));
  const pick = (id: string) => {
    setActiveIndex(0);
    slash?.onPick(id);
  };
  const handleMenuKey = (event: KeyboardEvent<HTMLTextAreaElement>): boolean => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActiveIndex((items.indexOf(active) + step + items.length) % items.length);
    } else if ((event.key === "Enter" || event.key === "Tab") && !event.shiftKey) {
      pick(active.id);
    } else if (event.key === "Escape") {
      setClosedDraft(draft);
    } else {
      return false;
    }
    return true;
  };
  const handleKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (isMenuOpen && !event.nativeEvent.isComposing && handleMenuKey(event)) {
      event.preventDefault();
    } else if (isModeShortcut(event)) {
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
      aria-controls={isMenuOpen ? menuId : undefined}
      aria-expanded={slash ? isMenuOpen : undefined}
      value={draft}
      placeholder={placeholder}
      rows={1}
      onChange={(event) => {
        setActiveIndex(0);
        onDraftChange(event.target.value);
      }}
      onKeyDown={handleKeyDown}
      className={joinClasses(
        "block field-sizing-content max-h-portrait-hero w-full resize-none bg-transparent p-1 text-text outline-none placeholder:text-muted",
        isHero ? "min-h-composer-input text-lg" : "flex-1 text-md",
      )}
    />
  );
  const menu = isMenuOpen && (
    <div className="absolute inset-x-0 bottom-full z-10 mb-2">
      <SlashMenu id={menuId} items={items} activeId={active.id} onPick={pick} />
    </div>
  );

  if (!isHero) {
    return (
      <div
        data-mode={mode}
        className={joinClasses("relative flex items-center gap-1 rounded-surface border-2 bg-surface p-2", mode === "away" ? "border-waiting" : "border-edge")}
      >
        {menu}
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
        "relative grid w-composer max-w-full gap-2 rounded-surface border-2 px-4 pt-4 pb-3",
        mode === "away" ? "composer-hero-away" : "composer-hero",
      )}
    >
      {menu}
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
