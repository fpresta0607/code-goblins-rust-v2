import { useState } from "react";
import type { AgentCommand } from "../stream-items";
import { Composer } from "../ui/composer";
import type { ComposerMode } from "../ui/composer-mode";
import { commandDraft, slashItems, slashQuery } from "../ui/slash-commands";
import { noop } from "./fixtures";

type ComposerFixtureProps = {
  variant: "hero" | "dock";
  initialMode: ComposerMode;
  placeholder: string;
  initialDraft?: string;
  commands?: readonly AgentCommand[];
};

export function ComposerFixture({ variant, initialMode, placeholder, initialDraft = "", commands }: ComposerFixtureProps) {
  const [mode, setMode] = useState(initialMode);
  const [draft, setDraft] = useState(initialDraft);
  const query = slashQuery(draft);
  const slash = commands && { items: query === null ? [] : slashItems(commands, query), onPick: (id: string) => setDraft(commandDraft(id)) };
  return (
    <Composer
      variant={variant}
      mode={mode}
      draft={draft}
      placeholder={placeholder}
      slash={slash}
      onDraftChange={setDraft}
      onModeChange={setMode}
      onAttach={noop}
      onDictate={noop}
      onSend={noop}
    />
  );
}
