import { useMemo, useRef, useState } from "react";
import { createSettingsClient } from "../settings-api";
import { SetupAgentsCard } from "../ui/cards/setup-agents-card";
import { SetupCeoCard } from "../ui/cards/setup-ceo-card";
import { SetupProjectsCard } from "../ui/cards/setup-projects-card";
import { failureMessage, mapLoadable } from "../ui/loadable";
import { useLoadable } from "../ui/use-loadable";
import { folderProject, setupAgents, type FirstRunState } from "./first-run-cards";
import { useShell } from "./shell-context";

/** The first run: the CEO walks the owner through three cards, and Home has a CEO to talk to after the last.
 * A press is sent once under its own operation; its failure is shown on the card, never retried by itself. */
export function FirstRun() {
  const { token, api, intents, projects, refresh, firstRun, setFirstRun } = useShell();
  const { step, profileId } = firstRun;
  const client = useMemo(() => createSettingsClient(token), [token]);
  const [isBusy, setIsBusy] = useState(false);
  const [failure, setFailure] = useState("");
  // A folder keeps its project ID, so adding it again after an unclear failure names the same project.
  const projectIds = useRef(new Map<string, string>());
  const overview = useLoadable(client.agents, "agents");
  const profiles = useLoadable(step === "ceo" ? client.ceoProfiles : null, "ceo-profiles");
  const agents = mapLoadable(overview.state, setupAgents);

  const go = (next: FirstRunState["step"]) => {
    setFailure("");
    setFirstRun({ ...firstRun, step: next });
  };
  const press = (send: () => Promise<void>) => {
    if (isBusy) return;
    setIsBusy(true);
    setFailure("");
    send()
      .catch((error: unknown) => setFailure(failureMessage(error)))
      .finally(() => setIsBusy(false));
  };

  if (step === "agents") {
    const act = (agentId: string) => {
      const row = agents.status === "ready" ? agents.data.find((agent) => agent.id === agentId) : undefined;
      if (!row) return;
      const isSignIn = row.status === "found";
      const scope = `${isSignIn ? "sign-in" : "install"}:${agentId}`;
      press(async () => {
        const operationId = intents.operation(scope, {});
        if (isSignIn) await client.signInAgent(agentId, operationId);
        else await client.installAgent(agentId, operationId);
        intents.complete(scope);
        overview.reload();
      });
    };
    return <SetupAgentsCard agents={agents} isBusy={isBusy} failure={failure} onAct={act} onRetry={overview.reload} onContinue={() => go("projects")} />;
  }

  if (step === "projects") {
    const addFolder = async (path: string) => {
      const folder = folderProject(path);
      if (!folder) throw new Error("Type the folder's whole path");
      const id = projectIds.current.get(folder.cwd) ?? `project-${crypto.randomUUID()}`;
      projectIds.current.set(folder.cwd, id);
      await api.registerProject({ id, ...folder });
      refresh();
    };
    return (
      <SetupProjectsCard
        projects={projects.map((project) => ({ id: project.id, name: project.name, path: project.cwd }))}
        onAddFolder={addFolder}
        onBack={() => go("agents")}
        onContinue={() => go("ceo")}
      />
    );
  }

  // The CEO works across every project; its own session runs from the first one the engine lists.
  const home = projects.at(0);
  const start = () => {
    if (!home || profileId === null) return;
    press(async () => {
      await api.startCeo(await api.setupCeo(home.id, profileId));
      refresh();
    });
  };
  return (
    <SetupCeoCard
      choices={mapLoadable(profiles.state, (list) => list.map((profile) => ({ id: profile.id, name: profile.label, harness: profile.vendor })))}
      selectedId={profileId}
      canStart={!isBusy && home !== undefined}
      failure={failure}
      onSelect={(id) => setFirstRun({ ...firstRun, profileId: id })}
      onRetry={profiles.reload}
      onBack={() => go("projects")}
      onStart={start}
    />
  );
}
