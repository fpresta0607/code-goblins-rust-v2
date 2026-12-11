import { useState, type ReactNode } from "react";
import type { Account, AvailableAgent, InstalledAgent, PendingUpdate } from "../settings-api";
import { AgentsSection } from "../ui/settings/agents-section";
import { noop } from "./fixtures";
import { AVAILABLE_AGENTS, FIXTURE_NOW, MODELS } from "./settings-fixtures";

type AgentsFixtureProps = {
  agents: readonly InstalledAgent[];
  accounts?: readonly Account[];
  available?: readonly AvailableAgent[];
  updates?: readonly PendingUpdate[];
  steps?: Readonly<Record<string, ReactNode>>;
  openAccountId?: string;
  isMoreOpen?: boolean;
  isBusy?: boolean;
};

export function AgentsFixture({ agents, accounts = [], available = AVAILABLE_AGENTS, updates = [], steps, openAccountId, isMoreOpen = false, isBusy = false }: AgentsFixtureProps) {
  const [isOpen, setIsOpen] = useState(isMoreOpen);
  const [models, setModels] = useState(MODELS);
  const [openId, setOpenId] = useState<string | null>(openAccountId ?? null);
  return (
    <AgentsSection
      agents={{ status: "ready", data: { agents: [...agents], available: [...available] } }}
      accounts={{ status: "ready", data: accounts }}
      models={{ status: "ready", data: models }}
      updates={updates}
      openAccountId={openId}
      isMoreAgentsOpen={isOpen}
      steps={steps}
      isBusy={isBusy}
      now={FIXTURE_NOW}
      onOpenAccount={setOpenId}
      onSignIn={noop}
      onSetDefaults={(_agentId, picked) =>
        setModels((current) => ({ ...current, defaults: { ...(picked.model ? { model: picked.model } : {}), ...(picked.effort ? { effort: picked.effort } : {}) } }))
      }
      onRefreshPrices={noop}
      onApplyUpdate={noop}
      onInstall={noop}
      onToggleMoreAgents={() => setIsOpen((current) => !current)}
      onRetry={noop}
      onRetryAccounts={noop}
      onRetryModels={noop}
    />
  );
}
