import type { EnvironmentScope } from "../settings-api";
import { mergeEnvironment } from "../ui/environment-rules";
import type { Loadable } from "../ui/loadable";
import type { EnvironmentView, SettingsData } from "../ui/settings/settings-types";
import {
  ACCOUNTS,
  AGENTS,
  AVAILABLE_AGENTS,
  CEO_RUNNER,
  CEO_RUNNER_CHOICES,
  CONNECTORS,
  DOCTOR,
  ENVIRONMENT_ATLAS,
  ENVIRONMENT_SHARED,
  KEYS,
  MODELS,
  PLAYBOOKS,
  PROJECTS,
  ARCHIVE_LISTING,
  ARCHIVED_CHAT,
  BACKUP_TAKEN,
  STORAGE,
  UNINSTALL_PLAN,
  UPDATES_NONE,
  UPDATES_TWO,
} from "./settings-fixtures";

const ready = <Data>(data: Data): Loadable<Data> => ({ status: "ready", data });
const LOADING = { status: "loading" } as const;
const UNAVAILABLE = { status: "unavailable" } as const;
const FAILED = { status: "error", message: "The controller did not answer" } as const;

const everySection = <State extends Loadable<never>>(state: State): SettingsData => ({
  updates: state,
  isAutoUpdate: state,
  accounts: state,
  models: state,
  agents: state,
  ceo: state,
  ceoChoices: state,
  keys: state,
  projects: state,
  environment: state,
  connectors: state,
  playbooks: state,
  storage: state,
  archive: state,
  archivedItem: state,
  backup: state,
  uninstallPlan: state,
  diagnostics: state,
});

/** Everything reported: several accounts, a plan at its limit, a missing key and two updates. */
export const SETTINGS_FULL: SettingsData = {
  updates: ready(UPDATES_TWO),
  isAutoUpdate: ready(true),
  accounts: ready(ACCOUNTS),
  models: ready(MODELS),
  agents: ready({ agents: [...AGENTS], available: [...AVAILABLE_AGENTS] }),
  ceo: ready(CEO_RUNNER),
  ceoChoices: ready(CEO_RUNNER_CHOICES),
  keys: ready(KEYS),
  projects: ready(PROJECTS),
  environment: ready({ variables: [], requests: [] }),
  connectors: ready(CONNECTORS),
  playbooks: ready(PLAYBOOKS),
  storage: ready(STORAGE),
  archive: ready(ARCHIVE_LISTING),
  archivedItem: ready(ARCHIVED_CHAT),
  backup: ready(BACKUP_TAKEN),
  uninstallPlan: ready(UNINSTALL_PLAN),
  diagnostics: ready(DOCTOR),
};

/** A fresh install: everything is reported and there is nothing in it. */
export const SETTINGS_EMPTY: SettingsData = {
  updates: ready(UPDATES_NONE),
  isAutoUpdate: ready(false),
  accounts: ready([]),
  models: LOADING,
  agents: ready({ agents: [], available: [] }),
  ceo: ready(null),
  ceoChoices: ready([]),
  keys: ready([]),
  projects: ready([]),
  environment: ready({ variables: [], requests: [] }),
  connectors: ready([]),
  playbooks: ready([]),
  storage: ready({ ...STORAGE, kinds: STORAGE.kinds.map((entry) => ({ ...entry, bytes: 0 })) }),
  archive: ready({ chat: { units: [], next: null }, turns: { units: [], next: null } }),
  archivedItem: LOADING,
  backup: ready(null),
  uninstallPlan: ready({ ...UNINSTALL_PLAN, install_dir: null, remove_data: false, removes: [], keeps: [{ path: UNINSTALL_PLAN.state_dir, why: "all engine data stays; --remove-data removes what the backup holds" }] }),
  diagnostics: ready({ ...DOCTOR, harnesses: [] }),
};

export const SETTINGS_LOADING: SettingsData = everySection(LOADING);
export const SETTINGS_FAILED: SettingsData = everySection(FAILED);

/** What the engine serves today: the CEO, connectors, playbooks and projects. The rest is not served yet. */
export const SETTINGS_TODAY: SettingsData = {
  ...everySection(UNAVAILABLE),
  ceo: ready(CEO_RUNNER),
  projects: ready(PROJECTS),
  connectors: ready(CONNECTORS),
  playbooks: ready(PLAYBOOKS),
};

/** A save that succeeds. */
export const saved = () => Promise.resolve();

/** The fixture variables a scope shows: atlas sets two of its own over the shared three. */
export function environmentFor(scope: EnvironmentScope): EnvironmentView {
  if (scope.kind === "all_projects") return { variables: mergeEnvironment([], ENVIRONMENT_SHARED.variables), requests: [] };
  const own = scope.project_id === "atlas" ? ENVIRONMENT_ATLAS.variables : [];
  return { variables: mergeEnvironment(ENVIRONMENT_SHARED.variables, own), requests: [] };
}
