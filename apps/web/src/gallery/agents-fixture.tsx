import { useState, type ReactNode } from "react";
import type { InstalledAgent, PendingUpdate } from "../settings-api";
import { AgentsSection } from "../ui/settings/agents-section";
import { noop } from "./fixtures";
import { REGISTRY } from "./settings-fixtures";

type AgentsFixtureProps = {
  agents: readonly InstalledAgent[];
  updates: readonly PendingUpdate[];
  steps?: Readonly<Record<string, ReactNode>>;
  isRegistryOpen?: boolean;
  isBusy?: boolean;
};

export function AgentsFixture({ agents, updates, steps, isRegistryOpen = false, isBusy = false }: AgentsFixtureProps) {
  const [isOpen, setIsOpen] = useState(isRegistryOpen);
  return (
    <AgentsSection
      agents={{ status: "ready", data: agents }}
      registry={{ status: "ready", data: REGISTRY }}
      updates={updates}
      isRegistryOpen={isOpen}
      steps={steps}
      isBusy={isBusy}
      onSignIn={noop}
      onApplyUpdate={noop}
      onInstall={noop}
      onToggleRegistry={() => setIsOpen((current) => !current)}
      onRetry={noop}
      onRetryRegistry={noop}
    />
  );
}
