import { SetupAgentsCard } from "../ui/cards/setup-agents-card";
import { SetupCeoCard } from "../ui/cards/setup-ceo-card";
import { SetupMachineCard } from "../ui/cards/setup-machine-card";
import { SetupProjectsCard } from "../ui/cards/setup-projects-card";
import { useShell } from "./shell-context";

export function FirstRun() {
  const { firstRun } = useShell();
  if (firstRun.step === "machine") {
    return (
      <SetupMachineCard
        data-feature="first-run-machine"
        machine={firstRun.machine}
        isInstalling={firstRun.isInstalling}
        isBusy={firstRun.isBusy}
        failure={firstRun.failureOn("machine")}
        progress={firstRun.progress}
        onInstall={firstRun.install}
        onInstallParts={firstRun.installParts}
        onRetry={firstRun.reloadMachine}
        onContinue={() => firstRun.go("agents")}
      />
    );
  }
  if (firstRun.step === "agents") {
    return (
      <SetupAgentsCard
        data-feature="first-run-agents"
        agents={firstRun.agents}
        steps={firstRun.signInSteps}
        isBusy={firstRun.isBusy}
        failure={firstRun.failureOn("agents")}
        isMoreOpen={firstRun.isMoreOpen}
        query={firstRun.query}
        onMoreChange={firstRun.setMoreOpen}
        onQueryChange={firstRun.setQuery}
        onAct={firstRun.act}
        onRetry={firstRun.reloadAgents}
        onContinue={() => firstRun.go("projects")}
      />
    );
  }
  if (firstRun.step === "projects") {
    return <SetupProjectsCard data-feature="first-run-projects" view={firstRun.projectsView} />;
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
