import type { ReactNode } from "react";
import { PanelBody } from "../panel-body";
import { StateLine } from "../state-line";
import { AccountsSection } from "./accounts-section";
import { AgentsSection } from "./agents-section";
import { CeoSection } from "./ceo-section";
import { ConnectorsSection } from "./connectors-section";
import { EnvironmentSection } from "./environment-section";
import { KeysSection } from "./keys-section";
import { PlaybooksSection } from "./playbooks-section";
import type { SettingsActions, SettingsData, SettingsFailures, SettingsSection, SettingsView } from "./settings-types";
import { StorageSection } from "./storage-section";
import { UpdatesSection } from "./updates-section";

/** The sections that load when the tile opens. Models and the registry load on demand. */
const OPENING_SECTIONS: readonly SettingsSection[] = ["updates", "accounts", "agents", "ceo", "keys", "environment", "connectors", "playbooks", "storage"];

type SettingsPanelProps = {
  data: SettingsData;
  view: SettingsView;
  failures: SettingsFailures;
  isBusy?: boolean;
  signInSteps?: Readonly<Record<string, ReactNode>>;
  actions: SettingsActions;
  /** The time the figures are read at. */
  now: number;
  decisionModel?: ReactNode;
  children?: ReactNode;
};

/** The body of the Settings tile: one list, from the app and its updates down to what it holds on disk.
    While everything is loading, or after everything failed, the list is one line and not the same line nine times. */
export function SettingsPanel({ data, view, failures, isBusy = false, signInSteps, actions, now, decisionModel, children }: SettingsPanelProps) {
  const agents = data.agents.status === "ready" ? data.agents.data : [];
  const updates = data.updates.status === "ready" ? data.updates.data.updates : [];
  const opening = OPENING_SECTIONS.map((section) => data[section]);
  const failed = opening.flatMap((state) => (state.status === "error" ? [state.message] : []));
  if (opening.every((state) => state.status === "loading")) {
    return (
      <PanelBody>
        <StateLine kind="loading" />
        {children}
      </PanelBody>
    );
  }
  if (failed.length === opening.length) {
    return (
      <PanelBody>
        <StateLine kind="error" text={failed[0]} onRetry={() => OPENING_SECTIONS.forEach(actions.onRetry)} />
        {children}
      </PanelBody>
    );
  }
  return (
    <PanelBody>
      <UpdatesSection
        updates={data.updates}
        isAutoUpdate={data.isAutoUpdate}
        failure={failures.updates}
        isBusy={isBusy}
        now={now}
        onApply={actions.onApplyUpdate}
        onApplyAll={actions.onApplyAllUpdates}
        onSetAutoUpdate={actions.onSetAutoUpdate}
        onRetry={() => actions.onRetry("updates")}
      />
      <AccountsSection
        accounts={data.accounts}
        models={data.models}
        openAccountId={view.openAccountId}
        failure={failures.accounts}
        isBusy={isBusy}
        now={now}
        onOpenAccount={actions.onOpenAccount}
        onSignIn={actions.onSignInAgent}
        onRetry={() => actions.onRetry("accounts")}
        onRetryModels={() => actions.onRetry("models")}
      />
      <AgentsSection
        agents={data.agents}
        registry={data.registry}
        updates={updates}
        isRegistryOpen={view.isRegistryOpen}
        steps={signInSteps}
        failure={failures.agents}
        isBusy={isBusy}
        onSignIn={actions.onSignInAgent}
        onApplyUpdate={actions.onApplyUpdate}
        onInstall={actions.onInstallAgent}
        onToggleRegistry={actions.onToggleRegistry}
        onRetry={() => actions.onRetry("agents")}
        onRetryRegistry={() => actions.onRetry("registry")}
      />
      <CeoSection ceo={data.ceo} choices={data.ceoChoices} agents={agents} failure={failures.ceo} onChoose={actions.onChooseCeo} onRetry={() => actions.onRetry("ceo")} />
      <KeysSection keys={data.keys} failure={failures.keys} onSave={actions.onSaveKey} onRemove={actions.onRemoveKey} onRetry={() => actions.onRetry("keys")} />
      {decisionModel}
      <EnvironmentSection
        projects={data.projects}
        environment={data.environment}
        scope={view.scope}
        agents={agents}
        failure={failures.environment}
        onScopeChange={actions.onScopeChange}
        onSave={actions.onSaveVariable}
        onRemove={actions.onRemoveVariable}
        onRetry={() => actions.onRetry("environment")}
      />
      <ConnectorsSection connectors={data.connectors} onRetry={() => actions.onRetry("connectors")} />
      <PlaybooksSection playbooks={data.playbooks} onRetry={() => actions.onRetry("playbooks")} />
      <StorageSection
        storage={data.storage}
        failure={failures.storage}
        onSetLimit={actions.onSetStorageLimit}
        onClear={actions.onClearStorage}
        onRetry={() => actions.onRetry("storage")}
      />
      {children}
    </PanelBody>
  );
}
