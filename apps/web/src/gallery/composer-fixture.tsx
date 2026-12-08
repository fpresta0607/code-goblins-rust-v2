import { useState } from "react";
import { Composer } from "../ui/composer";
import type { ComposerMode } from "../ui/composer-mode";
import { noop } from "./fixtures";

type ComposerFixtureProps = {
  variant: "hero" | "dock";
  initialMode: ComposerMode;
  placeholder: string;
  initialDraft?: string;
};

export function ComposerFixture({ variant, initialMode, placeholder, initialDraft = "" }: ComposerFixtureProps) {
  const [mode, setMode] = useState(initialMode);
  const [draft, setDraft] = useState(initialDraft);
  return (
    <Composer
      variant={variant}
      mode={mode}
      draft={draft}
      placeholder={placeholder}
      onDraftChange={setDraft}
      onModeChange={setMode}
      onAttach={noop}
      onDictate={noop}
      onSend={noop}
    />
  );
}
