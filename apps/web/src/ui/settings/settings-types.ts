import type {
  Account,
  AgentModels,
  CeoChoice,
  CeoRunner,
  Connector,
  EnvironmentRequest,
  EnvironmentScope,
  InstalledAgent,
  PendingUpdate,
  Playbook,
  ProjectRef,
  ProviderKey,
  RegistryAgent,
  ScopedVariable,
  StorageReport,
  UpdatesReport,
} from "../../settings-api";
import type { Loadable } from "../loadable";

/** The variables a scope shows, a project's laid over the ones for all projects. */
export type EnvironmentView = { variables: readonly ScopedVariable[]; requests: readonly EnvironmentRequest[] };

/** What the owner typed for one variable. A null value keeps the stored one. */
export type VariableDraft = { name: string; isSecret: boolean; value: string | null; agentIds: readonly string[] };

export type SettingsData = {
  updates: Loadable<UpdatesReport>;
  isAutoUpdate: Loadable<boolean>;
  accounts: Loadable<readonly Account[]>;
  /** The models of the account that is open. */
  models: Loadable<AgentModels>;
  agents: Loadable<readonly InstalledAgent[]>;
  registry: Loadable<readonly RegistryAgent[]>;
  ceo: Loadable<CeoRunner | null>;
  ceoChoices: Loadable<readonly CeoChoice[]>;
  keys: Loadable<readonly ProviderKey[]>;
  projects: Loadable<readonly ProjectRef[]>;
  environment: Loadable<EnvironmentView>;
  connectors: Loadable<readonly Connector[]>;
  playbooks: Loadable<readonly Playbook[]>;
  storage: Loadable<StorageReport>;
};

export type SettingsSection = keyof SettingsData;

/** What the last failed press said, under the section it was made in. */
export type SettingsFailures = Partial<Record<SettingsSection, string>>;

export type SettingsView = { openAccountId: string | null; isRegistryOpen: boolean; scope: EnvironmentScope };

export type SettingsActions = {
  onRetry: (section: SettingsSection) => void;
  onApplyUpdate: (update: PendingUpdate) => void;
  onApplyAllUpdates: () => void;
  onSetAutoUpdate: (isAutomatic: boolean) => void;
  onOpenAccount: (accountId: string | null) => void;
  onSignInAgent: (agentId: string) => void;
  /** Without an account it adds one for the agent. */
  onSignInAccount: (agentId: string, accountId?: string) => void;
  onInstallAgent: (agentId: string) => void;
  onToggleRegistry: () => void;
  onChooseCeo: (choiceId: string) => void;
  /** Rejects with the reason when the key was not saved. */
  onSaveKey: (provider: string, secret: string) => Promise<void>;
  onRemoveKey: (provider: string) => void;
  onScopeChange: (scope: EnvironmentScope) => void;
  /** Rejects with the reason when the variable was not saved. */
  onSaveVariable: (draft: VariableDraft) => Promise<void>;
  onRemoveVariable: (name: string) => void;
  onSetStorageLimit: (bytes: number) => void;
  onClearStorage: () => void;
};
