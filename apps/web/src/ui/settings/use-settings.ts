import { useState } from "react";
import type { SettingsClient } from "../../settings-api";
import { mergeEnvironment } from "../environment-rules";
import { failureMessage, mapLoadable, type Loadable } from "../loadable";
import { useLoadable } from "../use-loadable";
import type { EnvironmentView, SettingsActions, SettingsData, SettingsFailures, SettingsSection, SettingsView } from "./settings-types";

type LiveSettings = { data: SettingsData; view: SettingsView; failures: SettingsFailures; actions: SettingsActions; now: number };

/** Settings from the running engine. Data the engine does not serve yet stays "unavailable",
    and a press is sent once under its own operation: a failure is shown, never retried by itself. */
export function useSettings(client: SettingsClient): LiveSettings {
  const [view, setView] = useState<SettingsView>({ openAccountId: null, isRegistryOpen: false, scope: { kind: "all_projects" } });
  const [failures, setFailures] = useState<SettingsFailures>({});
  const [now, setNow] = useState(() => Date.now());
  const projectId = view.scope.kind === "project" ? view.scope.project_id : null;

  const updates = useLoadable(client.updates, "updates");
  const preference = useLoadable(client.updatePreference, "preference");
  const accounts = useLoadable(client.accounts, "accounts");
  const openAccount = accounts.state.status === "ready" ? accounts.state.data.find((account) => account.id === view.openAccountId) : undefined;
  const models = useLoadable(openAccount ? (signal) => client.agentModels(openAccount.agent_id, openAccount.id, signal) : null, `models:${openAccount?.id ?? ""}`);
  const agents = useLoadable(client.agents, "agents");
  const registry = useLoadable(view.isRegistryOpen ? client.registryAgents : null, "registry");
  const ceo = useLoadable(client.ceoRunner, "ceo");
  const ceoChoices = useLoadable(client.ceoChoices, "ceo-choices");
  const keys = useLoadable(client.keys, "keys");
  const projects = useLoadable(client.projects, "projects");
  const sharedEnvironment = useLoadable((signal) => client.environment({ kind: "all_projects" }, signal), "environment");
  const projectEnvironment = useLoadable(
    projectId === null ? null : (signal) => client.environment({ kind: "project", project_id: projectId }, signal),
    `environment:${projectId ?? ""}`,
  );
  const connectors = useLoadable(client.connectors, "connectors");
  const playbooks = useLoadable(client.playbooks, "playbooks");
  const storage = useLoadable(client.storage, "storage");

  const shared = sharedEnvironment.state;
  const environment: Loadable<EnvironmentView> =
    shared.status !== "ready"
      ? shared
      : projectId === null
        ? { status: "ready", data: { variables: mergeEnvironment([], shared.data.variables), requests: shared.data.requests } }
        : mapLoadable(projectEnvironment.state, (own) => ({ variables: mergeEnvironment(shared.data.variables, own.variables), requests: own.requests }));

  const reloads: Readonly<Record<SettingsSection, () => void>> = {
    updates: updates.reload,
    isAutoUpdate: preference.reload,
    accounts: accounts.reload,
    models: models.reload,
    agents: agents.reload,
    registry: registry.reload,
    ceo: ceo.reload,
    ceoChoices: ceoChoices.reload,
    keys: keys.reload,
    projects: projects.reload,
    environment: () => {
      sharedEnvironment.reload();
      projectEnvironment.reload();
    },
    connectors: connectors.reload,
    playbooks: playbooks.reload,
    storage: storage.reload,
  };

  /** Sends one press. Its failure is shown under its section until the next press there. */
  const press = (section: SettingsSection, send: () => Promise<void>) => {
    setNow(Date.now());
    setFailures((current) => ({ ...current, [section]: undefined }));
    send().catch((error: unknown) => setFailures((current) => ({ ...current, [section]: failureMessage(error) })));
  };
  const operationId = () => crypto.randomUUID();

  const actions: SettingsActions = {
    onRetry: (section) => {
      setNow(Date.now());
      reloads[section]();
    },
    onApplyUpdate: (update) =>
      press("updates", async () => {
        await client.applyUpdate(update, operationId());
        updates.reload();
      }),
    onApplyAllUpdates: () => press("updates", async () => updates.replace(await client.applyAllUpdates(operationId()))),
    onSetAutoUpdate: (isAutomatic) => press("updates", async () => preference.replace(await client.setUpdatePreference(isAutomatic))),
    onOpenAccount: (openAccountId) => setView((current) => ({ ...current, openAccountId })),
    onSignInAgent: (agentId) =>
      press("agents", async () => {
        await client.signInAgent(agentId, operationId());
      }),
    onSignInAccount: (agentId, accountId) =>
      press("accounts", async () => {
        await client.signInAgent(agentId, operationId(), accountId);
      }),
    onInstallAgent: (agentId) =>
      press("agents", async () => {
        await client.installAgent(agentId, operationId());
        agents.reload();
      }),
    onToggleRegistry: () => setView((current) => ({ ...current, isRegistryOpen: !current.isRegistryOpen })),
    onChooseCeo: (choiceId) =>
      press("ceo", async () => {
        ceoChoices.replace(await client.setCeoRunner(choiceId, operationId()));
        ceo.reload();
      }),
    onSaveKey: async (provider, secret) => {
      await client.saveKey(provider, secret);
      keys.reload();
    },
    onRemoveKey: (provider) =>
      press("keys", async () => {
        await client.removeKey(provider);
        keys.reload();
      }),
    onScopeChange: (scope) => setView((current) => ({ ...current, scope })),
    onSaveVariable: async (draft) => {
      await client.setVariable(view.scope, draft.name, { is_secret: draft.isSecret, ...(draft.value === null ? {} : { value: draft.value }), agent_ids: draft.agentIds });
      reloads.environment();
    },
    onRemoveVariable: (name) =>
      press("environment", async () => {
        await client.removeVariable(view.scope, name);
        reloads.environment();
      }),
    onSetStorageLimit: (bytes) => press("storage", async () => storage.replace(await client.setStorageLimit(bytes))),
    onClearStorage: () => press("storage", async () => storage.replace(await client.clearStorage(operationId()))),
  };

  const data: SettingsData = {
    updates: updates.state,
    isAutoUpdate: mapLoadable(preference.state, (stored) => stored.is_automatic),
    accounts: accounts.state,
    models: models.state,
    agents: mapLoadable(agents.state, (overview) => overview.agents),
    registry: registry.state,
    ceo: ceo.state,
    ceoChoices: ceoChoices.state,
    keys: keys.state,
    projects: projects.state,
    environment,
    connectors: connectors.state,
    playbooks: playbooks.state,
    storage: storage.state,
  };

  return { data, view, failures, actions, now };
}
