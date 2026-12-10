import { useState, type ReactNode } from "react";
import type { SetupAgents } from "../shell/first-run-cards";
import { SetupAgentsCard } from "../ui/cards/setup-agents-card";
import { ready, type Loadable } from "../ui/loadable";
import { SETUP_AGENTS } from "./card-fixtures";
import { noop } from "./fixtures";

type SetupAgentsFixtureProps = {
  agents?: Loadable<SetupAgents>;
  steps?: Readonly<Record<string, ReactNode>>;
  initialMoreOpen?: boolean;
  isBusy?: boolean;
  failure?: string;
};

export function SetupAgentsFixture({ agents = ready(SETUP_AGENTS), steps, initialMoreOpen = false, isBusy, failure }: SetupAgentsFixtureProps) {
  const [isMoreOpen, setMoreOpen] = useState(initialMoreOpen);
  const [query, setQuery] = useState("");
  return (
    <SetupAgentsCard
      agents={agents}
      steps={steps}
      isBusy={isBusy}
      failure={failure}
      isMoreOpen={isMoreOpen}
      query={query}
      onMoreChange={(isOpen) => {
        setMoreOpen(isOpen);
        setQuery("");
      }}
      onQueryChange={setQuery}
      onAct={noop}
      onContinue={noop}
    />
  );
}
