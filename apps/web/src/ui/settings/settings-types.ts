import type {
  Account,
  AgentDefaults,
  AgentModels,
  AgentOverview,
  Archived,
  BackupTaken,
  CeoChoice,
  CeoRunner,
  Connector,
  DoctorReport,
  EnvironmentRequest,
  EnvironmentScope,
  PendingUpdate,
  Playbook,
  ProjectRef,
  ProviderKey,
  ScopedVariable,
  StorageReport,
  UninstallPlan,
  UpdatesReport,
} from "../../settings-api";
import type { ArchiveListing, ArchiveRef } from "../archive-rules";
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
  agents: Loadable<AgentOverview>;
  ceo: Loadable<CeoRunner | null>;
  ceoChoices: Loadable<readonly CeoChoice[]>;
  keys: Loadable<readonly ProviderKey[]>;
  projects: Loadable<readonly ProjectRef[]>;
  environment: Loadable<EnvironmentView>;
  connectors: Loadable<readonly Connector[]>;
  playbooks: Loadable<readonly Playbook[]>;
  storage: Loadable<StorageReport>;
  archive: Loadable<ArchiveListing>;
  archivedItem: Loadable<Archived>;
  backup: Loadable<BackupTaken | null>;
  uninstallPlan: Loadable<UninstallPlan>;
  diagnostics: Loadable<DoctorReport>;
};

export type SettingsSection = keyof SettingsData;

/** What the last failed press said, under the section it was made in. */
export type SettingsFailures = Partial<Record<SettingsSection, string>>;

export type SettingsView = { openAccountId: string | null; isMoreAgentsOpen: boolean; scope: EnvironmentScope; openArchived: ArchiveRef | null; isRemovingData: boolean };

export type SettingsActions = {
  onRetry: (section: SettingsSection) => void;
  onApplyUpdate: (update: PendingUpdate) => void;
  onApplyAllUpdates: () => void;
  onSetAutoUpdate: (isAutomatic: boolean) => void;
  onOpenAccount: (accountId: string | null) => void;
  onSignInAgent: (agentId: string) => void;
  onInstallAgent: (agentId: string) => void;
  onToggleMoreAgents: () => void;
  onSetAgentDefaults: (agentId: string, defaults: AgentDefaults) => void;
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
  onOpenArchived: (ref: ArchiveRef | null) => void;
  onMoreArchive: () => void;
  onDeleteArchive: (throughMonth: string) => void;
  onBackUp: (path: string) => void;
  onRemoveDataChange: (isRemoving: boolean) => void;
};
