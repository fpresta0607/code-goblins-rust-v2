import { useState } from "react";
import type { AttachmentNotice, DraftAttachment } from "../chat-attachments";
import { shellCommand } from "../shell-command";
import type { AgentCommand } from "../stream-items";
import { Composer } from "../ui/composer";
import type { ComposerMode } from "../ui/composer-mode";
import type { MentionGoblin } from "../ui/goblin-mentions";
import type { Loadable } from "../ui/loadable";
import { commandDraft, slashItems, slashQuery } from "../ui/slash-commands";
import { noop } from "./fixtures";

const SWITCHED: Readonly<Partial<Record<ComposerMode, ComposerMode>>> = { ask: "away", away: "ask", unreadable: "ask" };

type ComposerFixtureProps = {
  variant: "hero" | "home" | "dock";
  onSend?: (draft: string) => void;
  initialMode: ComposerMode;
  placeholder: string;
  initialDraft?: string;
  commands?: readonly AgentCommand[];
  files?: Loadable<readonly string[]>;
  goblins?: readonly MentionGoblin[];
  attached?: readonly DraftAttachment[];
  attachmentNotice?: AttachmentNotice;
  canAttach?: boolean;
  isTurnRunning?: boolean;
  canSendNow?: boolean;
};

const NOTHING_ATTACHED: readonly DraftAttachment[] = [];

export function ComposerFixture({
  variant,
  onSend,
  initialMode,
  placeholder,
  initialDraft = "",
  commands,
  files,
  goblins = [],
  attached = NOTHING_ATTACHED,
  attachmentNotice,
  canAttach = true,
  isTurnRunning = false,
  canSendNow = false,
}: ComposerFixtureProps) {
  const [mode, setMode] = useState(initialMode);
  const [rows, setRows] = useState(attached);
  const [draft, setDraft] = useState(initialDraft);
  const switched = SWITCHED[mode];
  const query = slashQuery(draft);
  const slash = commands && { items: query === null ? [] : slashItems(commands, query), onPick: (id: string) => setDraft(commandDraft(id)) };
  return (
    <Composer
      variant={variant}
      mode={mode}
      draft={draft}
      isCommand={shellCommand(draft) !== null}
      placeholder={placeholder}
      slash={slash}
      mention={files && { files, goblins, onRetry: noop }}
      onDraftChange={setDraft}
      onModeSwitch={switched && (() => setMode(switched))}
      attachments={{ rows, notice: attachmentNotice ?? null, canAdd: canAttach, onAdd: noop, onPasteText: noop, onRemove: (key) => setRows(rows.filter((row) => row.key !== key)) }}
      onDictate={noop}
      onSend={onSend ? () => { onSend(draft); setDraft(""); } : noop}
      onSendNow={canSendNow ? noop : undefined}
      onStop={isTurnRunning ? noop : undefined}
    />
  );
}
