import type { ReactNode } from "react";
import type { NextSteps } from "../empty-panels";
import { AgentsSection } from "./agents-section";
import { CeoSection } from "./ceo-section";
import { ConnectorsSection } from "./connectors-section";
import { DiagnosticsSection } from "./diagnostics-section";
import { EnvironmentSection } from "./environment-section";
import { KeysSection } from "./keys-section";
import { PlaybooksSection } from "./playbooks-section";
import type { SettingsSectionId } from "../settings-sections";
import type { SettingsActions, SettingsData, SettingsFailures, SettingsView } from "./settings-types";
import { StorageSection } from "./storage-section";
import { UpdatesSection } from "./updates-section";

export type SettingsSlots = Partial<Record<"general" | "alerts" | "decision-model" | "phone" | "about", ReactNode>>;

export type SettingsBodyProps = {
  data: SettingsData;
  view: SettingsView;
  failures: SettingsFailures;
  actions: SettingsActions;
  now: number;
  isBusy?: boolean;
  signInSteps?: Readonly<Record<string, ReactNode>>;
  slots?: SettingsSlots;
  steps?: NextSteps;
};

export function SettingsSectionBody({ section, data, view, failures, actions, now, isBusy = false, signInSteps, slots = {}, steps }: SettingsBodyProps & { section: SettingsSectionId }) {
  const installed = data.agents.status === "ready" ? data.agents.data.agents : [];
  switch (section) {
    case "general":
    case "alerts":
    case "decision-model":
    case "phone":
      return slots[section];
    case "agents":
      return (
        <AgentsSection
          agents={data.agents}
          accounts={data.accounts}
          models={data.models}
          updates={data.updates.status === "ready" ? data.updates.data.updates : []}
          openAccountId={view.openAccountId}
          isMoreAgentsOpen={view.isMoreAgentsOpen}
          steps={signInSteps}
          failure={failures.agents}
          isBusy={isBusy}
          now={now}
          onOpenAccount={actions.onOpenAccount}
          onSignIn={actions.onSignInAgent}
          onApplyUpdate={actions.onApplyUpdate}
          onInstall={actions.onInstallAgent}
          onToggleMoreAgents={actions.onToggleMoreAgents}
          onRetry={() => actions.onRetry("agents")}
          onRetryAccounts={() => actions.onRetry("accounts")}
          onRetryModels={() => actions.onRetry("models")}
        />
      );
    case "ceo":
      return <CeoSection ceo={data.ceo} choices={data.ceoChoices} agents={installed} failure={failures.ceo} steps={steps} onChoose={actions.onChooseCeo} onRetry={() => actions.onRetry("ceo")} />;
    case "keys":
      return <KeysSection keys={data.keys} failure={failures.keys} onSave={actions.onSaveKey} onRemove={actions.onRemoveKey} onRetry={() => actions.onRetry("keys")} />;
    case "variables":
      return (
        <EnvironmentSection
          projects={data.projects}
          environment={data.environment}
          scope={view.scope}
          agents={installed}
          failure={failures.environment}
          onScopeChange={actions.onScopeChange}
          onSave={actions.onSaveVariable}
          onRemove={actions.onRemoveVariable}
          onRetry={() => actions.onRetry("environment")}
        />
      );
    case "connectors":
      return <ConnectorsSection connectors={data.connectors} steps={steps} onRetry={() => actions.onRetry("connectors")} />;
    case "playbooks":
      return <PlaybooksSection playbooks={data.playbooks} onRetry={() => actions.onRetry("playbooks")} />;
    case "storage":
      return (
        <StorageSection
          storage={data.storage}
          failure={failures.storage}
          onSetLimit={actions.onSetStorageLimit}
          onClear={actions.onClearStorage}
          onRetry={() => actions.onRetry("storage")}
          archive={{
            archive: data.archive,
            openItem: data.archivedItem,
            openRef: view.openArchived,
            failure: failures.archive,
            isBusy,
            now,
            onOpen: actions.onOpenArchived,
            onMore: actions.onMoreArchive,
            onDelete: actions.onDeleteArchive,
            onRetry: () => actions.onRetry("archive"),
            onRetryItem: () => actions.onRetry("archivedItem"),
          }}
          backup={{
            plan: data.uninstallPlan,
            backup: data.backup,
            isRemovingData: view.isRemovingData,
            failure: failures.backup,
            isBusy,
            onBackUp: actions.onBackUp,
            onUninstall: actions.onUninstall,
            uninstallReceipt: view.uninstallReceipt,
            onRemoveDataChange: actions.onRemoveDataChange,
            onRetryPlan: () => actions.onRetry("uninstallPlan"),
          }}
        />
      );
    case "diagnostics":
      return <DiagnosticsSection diagnostics={data.diagnostics} projects={data.projects} onRecheck={() => actions.onRetry("diagnostics")} />;
    case "about":
      return (
        <>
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
          {slots.about}
        </>
      );
  }
}
