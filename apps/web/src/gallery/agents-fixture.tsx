import { useState } from "react";
import type { InstalledAgent, PendingUpdate } from "../settings-api";
import { AgentsSection } from "../ui/settings/agents-section";
import { noop } from "./fixtures";
import { REGISTRY } from "./settings-fixtures";

type AgentsFixtureProps = { agents: readonly InstalledAgent[]; updates: readonly PendingUpdate[]; isRegistryOpen?: boolean };

export function AgentsFixture({ agents, updates, isRegistryOpen = false }: AgentsFixtureProps) {
  const [isOpen, setIsOpen] = useState(isRegistryOpen);
  return (
    <AgentsSection
      agents={{ status: "ready", data: agents }}
      registry={{ status: "ready", data: REGISTRY }}
      updates={updates}
      isRegistryOpen={isOpen}
      onSignIn={noop}
      onApplyUpdate={noop}
      onInstall={noop}
      onToggleRegistry={() => setIsOpen((current) => !current)}
      onRetry={noop}
      onRetryRegistry={noop}
    />
  );
}
