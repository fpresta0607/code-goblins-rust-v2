import { useId, useLayoutEffect, useRef, useState, type DragEvent, type KeyboardEvent } from "react";
import { pasteAction, takenFiles, type AttachmentNotice, type DraftAttachment } from "../chat-attachments";
import type { DraftSource } from "../chat-drafts";
import { DEFAULT_COMPOSER_PREFERENCES, sendKeyAction, sendNowShortcuts, type ComposerPreferences } from "../composer-preferences";
import type { DictationPhase } from "../dictation";
import { COMMAND_MARK } from "../shell-command";
import { AttachmentList } from "./attachment-list";
import { escapeAction, isInterruptKey } from "./composer-keys";
import { isModeShortcut, type ComposerMode } from "./composer-mode";
import { insertMention, mentionAt, mentionItems, type MentionToken } from "./file-mentions";
import { GlyphKey } from "./glyph-key";
import { goblinMentionItems, type MentionGoblin } from "./goblin-mentions";
import { recall, type RecallWalk } from "./history-recall";
import { IconButton } from "./icon-button";
import { joinClasses } from "./join-classes";
import { Keycap } from "./keycap";
import type { Loadable } from "./loadable";
import { MentionMenu } from "./mention-menu";
import { ModeButton } from "./mode-button";
import { SEND_KEY_LABELS, sendKeyKind } from "./send-key-kind";
import { SlashMenu, type SlashItem } from "./slash-menu";

export type ComposerSlash = { items: readonly SlashItem[]; onPick: (id: string) => void };
export type ComposerMention = { files: Loadable<readonly string[]>; goblins: readonly MentionGoblin[]; onRetry: () => void };
export type ComposerAttachments = {
  rows: readonly DraftAttachment[];
  notice: AttachmentNotice | null;
  canAdd: boolean;
  onAdd: (files: readonly File[]) => void;
  onRefuse?: (text: string) => void;
  onDesktopDrop?: (selection: number | null) => Promise<void>;
  onPasteText: (text: string) => void;
  onRemove: (key: string) => void;
};

type OpenMenu =
  | { kind: "slash"; items: readonly SlashItem[] }
  | { kind: "mention"; goblins: readonly SlashItem[]; files: readonly SlashItem[]; items: readonly SlashItem[]; token: MentionToken; mention: ComposerMention };

function mentionMenu(mention: ComposerMention, token: MentionToken): OpenMenu {
  const goblins = goblinMentionItems(mention.goblins, token.query);
  const files = mention.files.status === "ready" ? mentionItems(mention.files.data, token.query) : [];
  return { kind: "mention", goblins, files, items: [...goblins, ...files], token, mention };
}

type ComposerProps = {
  variant: "hero" | "dock";
  mode: ComposerMode;
  draft: string;
  isCommand?: boolean;
  placeholder: string;
  canSend?: boolean;
  slash?: ComposerSlash;
  mention?: ComposerMention;
  history?: readonly string[];
  onDraftChange: (draft: string, source?: DraftSource) => void;
  onModeSwitch?: () => void;
  attachments?: ComposerAttachments;
  isWaitingForTurn?: boolean;
  onDictate?: () => void;
  dictationPhase?: DictationPhase;
  onSend: () => void;
  onSendNow?: () => void;
  onStop?: () => void;
  onDismiss?: () => void;
  sendKeys?: ComposerPreferences;
};

const NO_HISTORY: readonly string[] = [];
const WAITING_PLACEHOLDER = "Waits for this turn";

const DOCK_EDGES: Readonly<Record<ComposerMode, string>> = {
  checking: "border-edge",
  ask: "border-edge",
  away: "border-waiting",
  saving: "border-edge",
  unreadable: "border-danger",
  unknown: "border-edge",
};

const HERO_EDGES: Readonly<Record<ComposerMode, string>> = {
  checking: "border-edge bg-surface",
  ask: "composer-hero",
  away: "composer-hero-away",
  saving: "border-edge bg-surface",
  unreadable: "border-danger bg-surface",
  unknown: "border-edge bg-surface",
};

const hasModifier = (event: KeyboardEvent) => event.shiftKey || event.ctrlKey || event.altKey || event.metaKey;

const TYPING_INPUTS: readonly string[] = ["insertText", "insertCompositionText"];

function draftSource(text: string, event: Event, isPasteAtStart: boolean): DraftSource {
  if (!(event instanceof InputEvent) || event.inputType === "insertFromDrop") return "inserted";
  if (event.inputType === "insertFromPaste" && isPasteAtStart) return "inserted";
  return text === COMMAND_MARK && event.data === COMMAND_MARK && TYPING_INPUTS.includes(event.inputType) ? "mark" : "typed";
}

export function Composer({
  variant,
  mode,
  draft,
  isCommand = false,
  placeholder,
  canSend = true,
  slash,
  mention,
  history = NO_HISTORY,
  onDraftChange,
  onModeSwitch,
  attachments,
  isWaitingForTurn = false,
  onDictate,
  dictationPhase = "idle",
  onSend,
  onSendNow,
  onStop,
  onDismiss,
  sendKeys = DEFAULT_COMPOSER_PREFERENCES,
}: ComposerProps) {
  const menuId = useId();
  const addFiles = (files: File[] | null) => {
    if (files === null || files.some((file) => file.webkitRelativePath)) {
      attachments?.onRefuse?.("This browser cannot check folder links, so folder drops require the desktop app");
    } else {
      attachments?.onAdd(files);
    }
  };
  const fieldRef = useRef<HTMLTextAreaElement>(null);
  const pickerRef = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    const field = fieldRef.current;
    if (!field || !attachments?.canAdd || !attachments.onDesktopDrop) return;
    const takeDrop = (event: Event) => {
      if (event instanceof CustomEvent && Number.isSafeInteger(event.detail)) void attachments.onDesktopDrop?.(event.detail);
    };
    field.addEventListener("goblins-drop", takeDrop);
    return () => field.removeEventListener("goblins-drop", takeDrop);
  }, [attachments]);
  const [isDropTarget, setIsDropTarget] = useState(false);
  const caretAfterDraft = useRef<number | null>(null);
  const isPasteAtStart = useRef(false);
  const [activeIndex, setActiveIndex] = useState(0);
  const [caret, setCaret] = useState(draft.length);
  const [walk, setWalk] = useState<RecallWalk | null>(null);
  const [draftWithMenuClosed, setDraftWithMenuClosed] = useState<string | null>(null);

  useLayoutEffect(() => {
    const placed = caretAfterDraft.current;
    if (placed === null) return;
    caretAfterDraft.current = null;
    fieldRef.current?.setSelectionRange(placed, placed);
  }, [draft]);

  const token = mention ? mentionAt(draft, caret) : null;
  const slashItems = slash?.items ?? [];
  const isShowingRecalled = walk?.shown === draft;
  const menu: OpenMenu | null =
    isCommand || draft === draftWithMenuClosed || isShowingRecalled
      ? null
      : slashItems.length > 0
        ? { kind: "slash", items: slashItems }
        : token && mention
          ? mentionMenu(mention, token)
          : null;
  const menuItems = menu?.items ?? [];
  const goblinsMenuId = `${menuId}-goblins`;
  const listIds = menu?.kind === "mention" ? [menu.goblins.length > 0 && goblinsMenuId, menu.files.length > 0 && menuId] : [menuItems.length > 0 && menuId];
  const controlledIds = listIds.filter((listId) => listId !== false).join(" ");
  const active = menuItems.at(Math.min(activeIndex, menuItems.length - 1));
  const isHero = variant === "hero";
  const keyKind = sendKeyKind(draft, onStop !== undefined, onSendNow !== undefined, isCommand);
  const isListening = dictationPhase === "starting" || dictationPhase === "listening";
  const dictate = (isLarge: boolean) => (
    <IconButton
      isLarge={isLarge}
      isStrong
      icon={isListening ? "stop-circle" : "mic"}
      label="Dictate"
      aria-pressed={isListening}
      disabled={!onDictate || dictationPhase === "transcribing"}
      onClick={onDictate}
    />
  );

  const pick = (id: string) => {
    setActiveIndex(0);
    if (menu?.kind !== "mention") {
      slash?.onPick(id);
      return;
    }
    const placed = insertMention(draft, menu.token, menu.goblins.find((goblin) => goblin.id === id)?.name ?? id);
    caretAfterDraft.current = placed.caret;
    setCaret(placed.caret);
    onDraftChange(placed.text);
  };
  const handleMenuKey = (event: KeyboardEvent<HTMLTextAreaElement>, chosen: SlashItem): boolean => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActiveIndex((menuItems.indexOf(chosen) + step + menuItems.length) % menuItems.length);
    } else if ((event.key === "Enter" || event.key === "Tab") && !event.shiftKey) {
      pick(chosen.id);
    } else {
      return false;
    }
    return true;
  };
  const recallMessage = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    const field = event.currentTarget;
    const step = recall(history, walk, draft, { start: field.selectionStart, end: field.selectionEnd }, event.key === "ArrowUp" ? "older" : "newer");
    if (!step) return;
    event.preventDefault();
    setWalk(step.walk);
    setCaret(step.draft.length);
    onDraftChange(step.draft);
  };
  const handleKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    const sendAction = sendKeyAction(event, sendKeys, onSendNow !== undefined);
    if (event.key === "Escape") {
      const action = escapeAction({ isMenuOpen: menu !== null, canDismiss: onDismiss !== undefined, canStop: onStop !== undefined });
      if (action === "none") return;
      event.preventDefault();
      if (action === "close-menu") setDraftWithMenuClosed(draft);
      if (action === "dismiss") onDismiss?.();
      if (action === "stop") onStop?.();
    } else if (active && handleMenuKey(event, active)) {
      event.preventDefault();
    } else if (onStop && isInterruptKey(event, { start: event.currentTarget.selectionStart, end: event.currentTarget.selectionEnd })) {
      event.preventDefault();
      onStop();
    } else if (isModeShortcut(event)) {
      event.preventDefault();
      onModeSwitch?.();
    } else if (sendAction !== null) {
      event.preventDefault();
      if (sendAction === "send-now") onSendNow?.();
      else if (canSend) onSend();
    } else if ((event.key === "ArrowUp" || event.key === "ArrowDown") && !hasModifier(event) && !menu && !isCommand) {
      recallMessage(event);
    }
  };
  const field = (
    <textarea
      ref={fieldRef}
      aria-label={placeholder}
      aria-controls={controlledIds || undefined}
      aria-expanded={slash || mention ? menu !== null : undefined}
      aria-keyshortcuts={onSendNow ? sendNowShortcuts(sendKeys) : undefined}
      value={draft}
      placeholder={isWaitingForTurn ? WAITING_PLACEHOLDER : placeholder}
      rows={1}
      onChange={(event) => {
        setActiveIndex(0);
        setCaret(event.target.selectionStart);
        onDraftChange(event.target.value, draftSource(event.target.value, event.nativeEvent, isPasteAtStart.current));
      }}
      onSelect={(event) => setCaret(event.currentTarget.selectionStart)}
      onKeyDown={handleKeyDown}
      onPaste={(event) => {
        isPasteAtStart.current = event.currentTarget.selectionStart === 0;
        if (!attachments?.canAdd) return;
        const clip = event.clipboardData;
        const text = clip.getData("text/plain");
        const action = pasteAction({ fileCount: clip.files.length, text, hasMarkup: clip.types.includes("text/html") });
        if (action === "leave" || (isCommand && action === "keep-as-file")) return;
        event.preventDefault();
        if (action === "attach") addFiles(takenFiles(clip.items));
        else attachments.onPasteText(text);
      }}
      className={joinClasses(
        "block field-sizing-content max-h-portrait-hero w-full resize-none bg-transparent p-1 text-text outline-none placeholder:text-muted",
        isHero ? "min-h-composer-input text-lg" : "flex-1 text-md",
      )}
    />
  );
  const carriesFiles = (event: DragEvent) => attachments?.canAdd === true && event.dataTransfer.types.includes("Files");
  const dropHandlers = {
    onDragOver: (event: DragEvent<HTMLDivElement>) => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      setIsDropTarget(true);
    },
    onDragLeave: (event: DragEvent<HTMLDivElement>) => {
      if (!(event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget))) setIsDropTarget(false);
    },
    onDrop: (event: DragEvent<HTMLDivElement>) => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      setIsDropTarget(false);
      addFiles(takenFiles(event.dataTransfer.items));
    },
  };
  const pickFiles = () => {
    if (window.__TAURI_INTERNALS__ && attachments?.onDesktopDrop) void attachments.onDesktopDrop(null);
    else pickerRef.current?.click();
  };
  const attachButton = (isLarge: boolean) => <IconButton isLarge={isLarge} isStrong icon="attach" label="Attach" disabled={!attachments?.canAdd} onClick={pickFiles} />;
  const attached = attachments && (
    <>
      <input
        ref={pickerRef}
        type="file"
        multiple
        hidden
        onChange={(event) => {
          addFiles(Array.from(event.target.files ?? []));
          event.target.value = "";
        }}
      />
      <AttachmentList rows={attachments.rows} notice={attachments.notice} onRemove={attachments.onRemove} />
      {isDropTarget && <span aria-hidden="true" className="tile-drop pointer-events-none absolute inset-0 rounded-surface" />}
    </>
  );
  const menuPanel = menu && (
    <div className="absolute inset-x-0 bottom-full z-10 mb-2">
      {menu.kind === "slash" ? (
        <SlashMenu id={menuId} items={menu.items} activeId={active?.id ?? ""} onPick={pick} />
      ) : (
        <MentionMenu
          id={menuId}
          goblinsId={goblinsMenuId}
          files={menu.mention.files}
          goblins={menu.goblins}
          items={menu.files}
          activeId={active?.id ?? ""}
          onPick={pick}
          onRetry={menu.mention.onRetry}
        />
      )}
    </div>
  );

  if (!isHero) {
    return (
      <div data-mode={mode} {...dropHandlers} className={joinClasses("relative grid gap-1 rounded-surface border-2 bg-surface p-2", DOCK_EDGES[mode])}>
        {menuPanel}
        {attached}
          <div className="flex min-w-0 items-center gap-1">
          {attachButton(false)}
          {field}
          {dictate(false)}
          {keyKind === "now" ? (
            <GlyphKey data-feature="send-now" glyph="now" label={SEND_KEY_LABELS.now} onClick={onSendNow} />
          ) : keyKind === "run" ? (
            <GlyphKey data-feature="shell-mode" glyph="run" label={SEND_KEY_LABELS.run} disabled={!canSend} onClick={onSend} />
          ) : (
            <GlyphKey glyph={keyKind} label={SEND_KEY_LABELS[keyKind]} disabled={keyKind === "send" && !canSend} onClick={keyKind === "stop" ? onStop : onSend} />
          )}
        </div>
      </div>
    );
  }

  const isHeroSendNow = keyKind === "now";
  return (
    <div
      data-mode={mode}
      {...dropHandlers}
      className={joinClasses(
        "relative grid w-composer max-w-full gap-2 rounded-surface border-2 px-4 pt-4 pb-3",
        HERO_EDGES[mode],
      )}
    >
      {menuPanel}
      {attached}
      {field}
      <div className="flex items-center justify-between gap-2">
        <span className="flex min-w-0 items-center gap-2">
          {attachButton(true)}
          <ModeButton isLarge mode={mode} onClick={onModeSwitch} />
        </span>
        <span className="flex flex-none items-center gap-2">
          {dictate(true)}
          {keyKind === "run" ? (
            <Keycap data-feature="shell-mode" isLarge icon="terminal" disabled={!canSend} onClick={onSend}>
              {SEND_KEY_LABELS.run}
            </Keycap>
          ) : (
            <Keycap isLarge icon="send" disabled={!isHeroSendNow && !canSend} onClick={isHeroSendNow ? onSendNow : onSend}>
              {SEND_KEY_LABELS[isHeroSendNow ? "now" : "send"]}
            </Keycap>
          )}
        </span>
      </div>
    </div>
  );
}
