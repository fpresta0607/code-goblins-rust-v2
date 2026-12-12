import { useMemo, useState } from "react";
import { createSettingsClient } from "../settings-api";
import { createSetupClient, type SetupPrepared } from "../setup-api";
import { failureMessage, mapLoadable } from "../ui/loadable";
import { useAgentSignIn } from "../ui/use-agent-sign-in";
import { useLoadable } from "../ui/use-loadable";
import { useOperationPress } from "../use-operation-press";
import type { CeoBinding, Project, WorkspaceClient } from "../workspace-api";
import { ceoRunners, machineLoadable, setupAgents, type FirstRunStep, type SetupAgents } from "./first-run-cards";
import { useProjectFolders } from "./use-project-folders";

const INSTALL_PROGRESS = "Installing";
const PARTS_PROGRESS = "Downloading, checking its SHA-256 and installing";

type FirstRunSources = {
  token: string;
  api: WorkspaceClient;
  ceo: CeoBinding | null;
  projects: readonly Project[];
  isNeeded: boolean;
  refresh: () => void;
  openTerminal: (sessionId: string) => void;
  onFinish: () => void;
};

export function useFirstRun({ token, api, ceo, projects, isNeeded, refresh, openTerminal, onFinish }: FirstRunSources) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const setupClient = useMemo(() => createSetupClient(token), [token]);
  const [step, setStep] = useState<FirstRunStep>("machine");
  const [hasPressedInstall, setPressedInstall] = useState(false);
  const [partsAttempt, setPartsAttempt] = useState(0);
  const [chosenProjectId, setChosenProjectId] = useState<string | null>(null);
  const [runnerId, setRunnerId] = useState<string | null>(null);
  const [isMoreOpen, setMoreOpen] = useState(false);
  const [query, setQuery] = useState("");
  const operation = useOperationPress<FirstRunStep>();
  const overview = useLoadable(isNeeded ? client.agents : null, "agents");
  const setup = useLoadable(isNeeded ? setupClient.statusHere : null, "setup");
  const machine = machineLoadable(setup.state);
  const isMachineShown = step === "machine" && (hasPressedInstall || (machine.status === "ready" && machine.data.isWaiting));
  const shownStep: FirstRunStep = step === "machine" && !isMachineShown ? "agents" : step;
  const reported = mapLoadable(overview.state, setupAgents);
  const projectId = ceo?.project_id ?? chosenProjectId;
  const isBusy = operation.busy !== null;
  const rows = reported.status === "ready" ? [...reported.data.shown, ...reported.data.more] : [];
  const nameOf = (agentId: string) => rows.find((agent) => agent.id === agentId)?.name ?? agentId;
  const installing = operation.busy?.key.startsWith("install:") ? operation.busy.key.slice("install:".length) : null;
  const marked = (list: SetupAgents["shown"]) => list.map((agent) => (agent.id === installing ? { ...agent, status: "installing" as const } : agent));
  const agents =
    reported.status === "error"
      ? { status: "error" as const, message: "Agents could not be read" }
      : mapLoadable(reported, ({ shown, more }) => ({ shown: marked(shown), more: marked(more) }));
  const send = (key: string, words: string, work: (operationId: string) => Promise<unknown>) =>
    operation.press({ key, scope: "agents" }, async (operationId) => {
      try {
        await work(operationId);
      } catch {
        throw new Error(words);
      }
    });
  const signIn = useAgentSignIn({
    client,
    agents: overview.state.status === "ready" ? overview.state.data.agents : [],
    isBusy,
    press: (key, work) => void send(key, `Could not sign in ${nameOf(key.split(":")[1])}`, work),
    isPlain: true,
    reloadAgents: overview.reload,
    openTerminal,
  });

  const act = (agentId: string) => {
    const row = rows.find((agent) => agent.id === agentId);
    if (!row) return;
    if (row.status === "found") {
      signIn.signIn(agentId);
      return;
    }
    void send(`install:${agentId}`, `Could not install ${row.name}`, async (operationId) => {
      try {
        await client.installAgent(agentId, operationId);
        setMoreOpen(false);
      } finally {
        overview.reload();
      }
    });
  };

  const install = () => {
    setPressedInstall(true);
    void operation.press({ key: "machine-install", scope: "machine" }, async () => {
      let prepared: SetupPrepared;
      try {
        prepared = await setupClient.install();
      } catch (error) {
        setup.reload();
        throw new Error(`Install failed: ${failureMessage(error)}`);
      }
      if (prepared.outcome === "installed") {
        try {
          setup.replace(await setupClient.statusHere());
        } catch (error) {
          setup.reload();
          throw new Error(`Installed, but not read again: ${failureMessage(error)}`);
        }
        return;
      }
      setup.reload();
      if (prepared.outcome === "refused") throw new Error(`Not installed: ${prepared.reason}`);
      throw new Error(`Install failed: ${prepared.reason}`);
    });
  };

  const installParts = () => {
    setPressedInstall(true);
    void operation.press({ key: `machine-parts:${partsAttempt}`, scope: "machine" }, async (operationId) => {
      let answer: Awaited<ReturnType<typeof setupClient.installParts>>;
      try {
        answer = await setupClient.installParts(operationId);
      } catch (error) {
        setup.reload();
        throw new Error(`Download failed: ${failureMessage(error)}`);
      }
      setup.replace(answer.report);
      if (answer.prepared.outcome === "installed") return;
      setPartsAttempt((attempt) => attempt + 1);
      throw new Error(`Not installed: ${answer.prepared.reason}`);
    });
  };

  const failureOn = (shown: FirstRunStep) => (operation.failure?.scope === shown ? operation.failure.message : undefined);
  const projectsView = useProjectFolders({
    token,
    api,
    projects,
    isNeeded: isNeeded && step === "projects",
    isBusy,
    failure: failureOn("projects"),
    selectedId: projectId,
    press: operation.press,
    refresh,
    onSelect: setChosenProjectId,
    onBack: () => setStep("agents"),
    onContinue: () => setStep("ceo"),
  });

  const start = () => {
    if (ceo) {
      void operation.press({ key: `start:${ceo.chat_id}`, scope: "ceo" }, async () => {
        await api.startCeo(ceo);
        refresh();
        onFinish();
      });
      return;
    }
    if (projectId === null || runnerId === null) return;
    void operation.press({ key: `setup:${projectId}:${runnerId}`, scope: "ceo" }, async () => {
      const binding = await api.setupCeo(projectId, runnerId);
      refresh();
      await api.startCeo(binding);
      refresh();
      onFinish();
    });
  };

  return {
    step: shownStep,
    go: setStep,
    machine,
    isInstalling: operation.busy?.key === "machine-install" || (operation.busy?.key.startsWith("machine-parts:") ?? false),
    progress: operation.busy?.key.startsWith("machine-parts:") ? PARTS_PROGRESS : INSTALL_PROGRESS,
    install,
    installParts,
    reloadMachine: setup.reload,
    agents,
    signInSteps: signIn.steps,
    reloadAgents: overview.reload,
    runners: mapLoadable(overview.state, ceoRunners),
    projectsView,
    isMoreOpen,
    setMoreOpen: (isOpen: boolean) => {
      setMoreOpen(isOpen);
      setQuery("");
    },
    query,
    setQuery,
    runnerId,
    chooseRunner: setRunnerId,
    isSetUp: ceo !== null,
    isBusy,
    canStart: !isBusy && (ceo !== null || (projectId !== null && runnerId !== null)),
    failureOn,
    act,
    start,
  };
}

export type FirstRun = ReturnType<typeof useFirstRun>;
