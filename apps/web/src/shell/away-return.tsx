import { AwayReport } from "../ui/cards/away-report";
import { PanelDialog } from "../ui/panel-dialog";
import { reportView, type ReportNames } from "./away-model";
import { nameOrRole, questMember, memberForChat } from "./crew-model";
import { useShell } from "./shell-context";

export function AwayReturn() {
  const { away, crewSources, isPhone, openCommandCenter } = useShell();
  const { report } = away;
  if (report?.status !== "ready") return null;

  const names: ReportNames = {
    project: (projectId) => crewSources.projects.find((project) => project.id === projectId)?.name ?? projectId,
    goblinForTask: (taskId) => {
      const task = crewSources.tasks.find((candidate) => candidate.id === taskId);
      const member = task && questMember(task, crewSources);
      return member ? { persona: member.persona, name: nameOrRole(member) } : null;
    },
    goblinForChat: (chatId) => {
      const member = memberForChat(chatId, crewSources);
      return member ? { persona: member.persona, name: nameOrRole(member) } : null;
    },
  };
  const view = reportView(report.data, names);
  return (
    <PanelDialog label="While you were away" isFullScreen={isPhone} data-feature="away-report" onClose={away.closeReport}>
      <AwayReport
        duration={view.duration}
        problems={view.problems}
        needsYou={view.needsYou}
        finished={view.finished}
        decisions={view.decisions}
        acts={view.acts}
        underWay={view.underWay}
        spent={view.spent}
        heldShows={view.heldShows}
        changes={away.changes}
        onOpenNeeds={() => {
          away.closeReport();
          openCommandCenter();
        }}
        onClose={away.closeReport}
      />
    </PanelDialog>
  );
}
