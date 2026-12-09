import { useState } from "react";
import type { AgentCommand } from "../stream-items";
import { Composer } from "../ui/composer";
import type { ComposerMode } from "../ui/composer-mode";
import type { MentionGoblin } from "../ui/goblin-mentions";
import type { Loadable } from "../ui/loadable";
import { commandDraft, slashItems, slashQuery } from "../ui/slash-commands";
import { noop } from "./fixtures";

const SWITCHED: Readonly<Partial<Record<ComposerMode, ComposerMode>>> = { ask: "away", away: "ask", unreadable: "ask" };

type ComposerFixtureProps = {
  variant: "hero" | "dock";
  initialMode: ComposerMode;
  placeholder: string;
  initialDraft?: string;
  commands?: readonly AgentCommand[];
  files?: Loadable<readonly string[]>;
  goblins?: readonly MentionGoblin[];
  isTurnRunning?: boolean;
  canSendNow?: boolean;
};

export function ComposerFixture({ variant, initialMode, placeholder, initialDraft = "", commands, files, goblins = [], isTurnRunning = false, canSendNow = false }: ComposerFixtureProps) {
  const [mode, setMode] = useState(initialMode);
  const [draft, setDraft] = useState(initialDraft);
  const switched = SWITCHED[mode];
  const query = slashQuery(draft);
  const slash = commands && { items: query === null ? [] : slashItems(commands, query), onPick: (id: string) => setDraft(commandDraft(id)) };
  return (
    <Composer
      variant={variant}
      mode={mode}
      draft={draft}
      placeholder={placeholder}
      slash={slash}
      mention={files && { files, goblins, onRetry: noop }}
      onDraftChange={setDraft}
      onModeSwitch={switched && (() => setMode(switched))}
      onAttach={noop}
      onDictate={noop}
      onSend={noop}
      onSendNow={canSendNow ? noop : undefined}
      onStop={isTurnRunning ? noop : undefined}
    />
  );
}
