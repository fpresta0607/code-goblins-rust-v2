import { useMemo, useState } from "react";
import { createSettingsClient } from "../settings-api";
import { mapLoadable } from "../ui/loadable";
import { useAgentSignIn } from "../ui/use-agent-sign-in";
import { useLoadable } from "../ui/use-loadable";
import { useOperationPress } from "../use-operation-press";
import type { CeoBinding, Project, WorkspaceClient } from "../workspace-api";
import { ceoRunners, folderProject, setupAgents, type FirstRunStep } from "./first-run-cards";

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
  const [step, setStep] = useState<FirstRunStep>("agents");
  const [chosenProjectId, setChosenProjectId] = useState<string | null>(null);
  const [runnerId, setRunnerId] = useState<string | null>(null);
  const [folder, setFolder] = useState<string | null>(null);
  const operation = useOperationPress<FirstRunStep>();
  const overview = useLoadable(isNeeded ? client.agents : null, "agents");
  const agents = mapLoadable(overview.state, setupAgents);
  const projectId = ceo?.project_id ?? chosenProjectId;
  const isBusy = operation.busy !== null;
  const signIn = useAgentSignIn({
    client,
    agents: overview.state.status === "ready" ? overview.state.data.agents : [],
    isBusy,
    press: (key, send) => void operation.press({ key, scope: "agents" }, send),
    reloadAgents: overview.reload,
    openTerminal,
  });

  const act = (agentId: string) => {
    const row = agents.status === "ready" ? agents.data.find((agent) => agent.id === agentId) : undefined;
    if (!row) return;
    if (row.status === "found") {
      signIn.signIn(agentId);
      return;
    }
    void operation.press({ key: `install:${agentId}`, scope: "agents" }, async (operationId) => {
      await client.installAgent(agentId, operationId);
      overview.reload();
    });
  };

  const addFolder = () => {
    if (folder === null) return;
    const project = folderProject(folder);
    void operation.press({ key: `folder:${project?.cwd ?? folder}`, scope: "projects" }, async (projectIdForFolder) => {
      if (!project) throw new Error("Type the folder's whole path");
      await api.registerProject({ id: projectIdForFolder, ...project });
      setFolder(null);
      refresh();
    });
  };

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
    step,
    go: setStep,
    agents,
    signInSteps: signIn.steps,
    reloadAgents: overview.reload,
    runners: mapLoadable(overview.state, ceoRunners),
    projects: projects.map((project) => ({ id: project.id, name: project.name, path: project.cwd })),
    projectId,
    chooseProject: setChosenProjectId,
    folder,
    setFolder,
    runnerId,
    chooseRunner: setRunnerId,
    isSetUp: ceo !== null,
    isBusy,
    canStart: !isBusy && (ceo !== null || (projectId !== null && runnerId !== null)),
    failureOn: (shown: FirstRunStep) => (operation.failure?.scope === shown ? operation.failure.message : undefined),
    act,
    addFolder,
    start,
  };
}

export type FirstRun = ReturnType<typeof useFirstRun>;
