import { SetupAgentsCard } from "../ui/cards/setup-agents-card";
import { SetupCeoCard } from "../ui/cards/setup-ceo-card";
import { SetupProjectsCard } from "../ui/cards/setup-projects-card";
import { useShell } from "./shell-context";

export function FirstRun() {
  const { firstRun } = useShell();
  if (firstRun.step === "agents") {
    return (
      <SetupAgentsCard
        data-feature="first-run-agents"
        agents={firstRun.agents}
        steps={firstRun.signInSteps}
        isBusy={firstRun.isBusy}
        failure={firstRun.failureOn("agents")}
        onAct={firstRun.act}
        onRetry={firstRun.reloadAgents}
        onContinue={() => firstRun.go("projects")}
      />
    );
  }
  if (firstRun.step === "projects") {
    return (
      <SetupProjectsCard
        data-feature="first-run-projects"
        projects={firstRun.projects}
        selectedId={firstRun.projectId}
        folder={firstRun.folder}
        isBusy={firstRun.isBusy}
        failure={firstRun.failureOn("projects")}
        onSelect={firstRun.chooseProject}
        onFolderChange={firstRun.setFolder}
        onAddFolder={firstRun.addFolder}
        onBack={() => firstRun.go("agents")}
        onContinue={() => firstRun.go("ceo")}
      />
    );
  }
  return (
    <SetupCeoCard
      data-feature="first-run-ceo"
      choices={firstRun.runners}
      selectedId={firstRun.runnerId}
      isSetUp={firstRun.isSetUp}
      canStart={firstRun.canStart}
      failure={firstRun.failureOn("ceo")}
      onSelect={firstRun.chooseRunner}
      onRetry={firstRun.reloadAgents}
      onBack={() => firstRun.go("projects")}
      onStart={firstRun.start}
    />
  );
}
