import { useState, type ReactNode } from "react";
import { ARCHIVE_KINDS, type BackupTaken, type SettingsClient } from "../../settings-api";
import { archiveKey, kindsWithMore, withPage, type ArchiveListing } from "../archive-rules";
import { mergeEnvironment } from "../environment-rules";
import { useOperationPress } from "../../use-operation-press";
import { mapLoadable, ready, type Loadable } from "../loadable";
import { useAgentSignIn } from "../use-agent-sign-in";
import { useLoadable } from "../use-loadable";
import type { EnvironmentView, SettingsActions, SettingsData, SettingsFailures, SettingsSection, SettingsView } from "./settings-types";

type LiveSettings = {
  data: SettingsData;
  view: SettingsView;
  failures: SettingsFailures;
  isBusy: boolean;
  signInSteps: Readonly<Record<string, ReactNode>>;
  actions: SettingsActions;
  now: number;
};

/** Settings from the running engine. Data the engine does not serve yet stays "unavailable",
    and a press is sent once under its own operation: a failure is shown, never retried by itself. */
export function useSettings(client: SettingsClient, openTerminal: (sessionId: string) => void): LiveSettings {
  const [view, setView] = useState<SettingsView>({ openAccountId: null, isMoreAgentsOpen: false, scope: { kind: "all_projects" }, openArchived: null, isRemovingData: false });
  const operation = useOperationPress<SettingsSection>();
  const [now, setNow] = useState(() => Date.now());
  const projectId = view.scope.kind === "project" ? view.scope.project_id : null;

  const updates = useLoadable(client.updates, "updates");
  const preference = useLoadable(client.updatePreference, "preference");
  const accounts = useLoadable(client.accounts, "accounts");
  const openAccount = accounts.state.status === "ready" ? accounts.state.data.find((account) => account.id === view.openAccountId) : undefined;
  const models = useLoadable(openAccount ? (signal) => client.agentModels(openAccount.agent_id, openAccount.id, signal) : null, `models:${openAccount?.id ?? ""}`);
  const agents = useLoadable(client.agents, "agents");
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
  const archive = useLoadable(async (signal): Promise<ArchiveListing> => {
    const [chat, turns] = await Promise.all(ARCHIVE_KINDS.map((kind) => client.archivedPage(kind, null, signal)));
    return { chat, turns };
  }, "archive");
  const openArchived = view.openArchived;
  const archivedItem = useLoadable(
    openArchived === null ? null : (signal) => client.archived(openArchived.kind, openArchived.id, signal),
    `archived:${openArchived === null ? "" : archiveKey(openArchived)}`,
  );
  const diagnostics = useLoadable(client.doctor, "diagnostics");
  const isRemovingData = view.isRemovingData;
  const uninstallPlan = useLoadable((signal) => client.uninstallPlan(isRemovingData, signal), `uninstall-plan:${isRemovingData}`);
  const [backup, setBackup] = useState<Loadable<BackupTaken | null>>(ready(null));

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
    archive: archive.reload,
    archivedItem: archivedItem.reload,
    diagnostics: diagnostics.reload,
    backup: () => setBackup((current) => (current.status === "loading" ? current : ready(null))),
    uninstallPlan: uninstallPlan.reload,
  };

  const press = (section: SettingsSection, key: string, send: (operationId: string) => Promise<void>) => {
    setNow(Date.now());
    void operation.press({ key: `${section}:${key}`, scope: section }, send);
  };
  const isBusy = operation.busy !== null;
  const signIn = useAgentSignIn({
    client,
    agents: agents.state.status === "ready" ? agents.state.data.agents : [],
    isBusy,
    press: (key, send) => press("agents", key, send),
    reloadAgents: agents.reload,
    openTerminal,
  });

  const actions: SettingsActions = {
    onRetry: (section) => {
      setNow(Date.now());
      reloads[section]();
    },
    onApplyUpdate: (update) =>
      press("updates", `apply:${update.kind}:${update.id}:${update.part}:${update.available_version}`, async (operationId) => {
        await client.applyUpdate(update, operationId);
        updates.reload();
      }),
    onApplyAllUpdates: () => {
      if (updates.state.status !== "ready") return;
      const offers = updates.state.data.updates.filter((update) => update.state === "ready");
      press("updates", "apply-all", async (operationId) => {
        const report = await client.applyAllUpdates(operationId, offers);
        updates.replace(report);
        const app = offers.find((offer) => offer.kind === "app");
        if (app && !report.updates.some((item) => item.kind !== "app" && item.state === "failed")) {
          await client.applyUpdate(app, operationId);
        }
      });
    },
    onSetAutoUpdate: (isAutomatic) => press("updates", `automatic:${isAutomatic}`, async () => preference.replace(await client.setUpdatePreference(isAutomatic))),
    onOpenAccount: (openAccountId) => setView((current) => ({ ...current, openAccountId })),
    onSignInAgent: (agentId) => signIn.signIn(agentId),
    onInstallAgent: (agentId) =>
      press("agents", `install:${agentId}`, async (operationId) => {
        await client.installAgent(agentId, operationId);
        agents.reload();
      }),
    onToggleMoreAgents: () => setView((current) => ({ ...current, isMoreAgentsOpen: !current.isMoreAgentsOpen })),
    onChooseCeo: (choiceId) =>
      press("ceo", `runner:${choiceId}`, async (operationId) => {
        ceoChoices.replace(await client.setCeoRunner(choiceId, operationId));
        ceo.reload();
      }),
    onSaveKey: async (provider, secret) => {
      await client.saveKey(provider, secret);
      keys.reload();
    },
    onRemoveKey: (provider) =>
      press("keys", `remove:${provider}`, async () => {
        await client.removeKey(provider);
        keys.reload();
      }),
    onScopeChange: (scope) => setView((current) => ({ ...current, scope })),
    onSaveVariable: async (draft) => {
      await client.setVariable(view.scope, draft.name, { is_secret: draft.isSecret, ...(draft.value === null ? {} : { value: draft.value }), agent_ids: draft.agentIds });
      reloads.environment();
    },
    onRemoveVariable: (name) =>
      press("environment", `remove:${name}`, async () => {
        await client.removeVariable(view.scope, name);
        reloads.environment();
      }),
    onSetStorageLimit: (bytes) => press("storage", `limit:${bytes}`, async () => storage.replace(await client.setStorageLimit(bytes))),
    onClearStorage: () => press("storage", "clear", async (operationId) => storage.replace(await client.clearStorage(operationId))),
    onOpenArchived: (ref) => setView((current) => ({ ...current, openArchived: ref })),
    onMoreArchive: () => {
      if (archive.state.status !== "ready") return;
      const shown = archive.state.data;
      press("archive", "more", async () => {
        let listing = shown;
        for (const kind of kindsWithMore(shown)) listing = withPage(listing, kind, await client.archivedPage(kind, shown[kind].next));
        archive.replace(listing);
      });
    },
    onDeleteArchive: (throughMonth) =>
      press("archive", `delete:${throughMonth}`, async (operationId) => {
        await client.deleteArchive(operationId, throughMonth);
        setView((current) => ({ ...current, openArchived: null }));
        archive.reload();
        storage.reload();
      }),
    onBackUp: (path) => {
      const before = backup;
      press("backup", `back-up:${path}`, async (operationId) => {
        setBackup({ status: "loading" });
        try {
          setBackup(ready(await client.backUp(operationId, path)));
        } catch (error) {
          setBackup(before);
          throw error;
        }
      });
    },
    onRemoveDataChange: (isRemoving) => setView((current) => ({ ...current, isRemovingData: isRemoving })),
  };

  const data: SettingsData = {
    updates: updates.state,
    isAutoUpdate: mapLoadable(preference.state, (stored) => stored.is_automatic),
    accounts: accounts.state,
    models: models.state,
    agents: agents.state,
    ceo: ceo.state,
    ceoChoices: ceoChoices.state,
    keys: keys.state,
    projects: projects.state,
    environment,
    connectors: connectors.state,
    playbooks: playbooks.state,
    storage: storage.state,
    archive: archive.state,
    archivedItem: archivedItem.state,
    diagnostics: diagnostics.state,
    backup,
    uninstallPlan: uninstallPlan.state,
  };

  const failures: SettingsFailures = operation.failure ? { [operation.failure.scope]: operation.failure.message } : {};
  return { data, view, failures, isBusy, signInSteps: signIn.steps, actions, now };
}
