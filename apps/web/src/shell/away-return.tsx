import { AwayCard } from "../ui/cards/away-card";
import { AwayReport } from "../ui/cards/away-report";
import { reportView, type ReportNames } from "./away-model";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

export function AwayReturn({ onClose }: { onClose: () => void }) {
  const { away, crewSources } = useShell();
  const { report } = away;
  if (report === null || report.status === "loading" || report.status === "unavailable") return null;
  if (report.status === "error") return <StatusLine tone="danger" text={report.message} />;

  const names: ReportNames = {
    project: (projectId) => crewSources.projects.find((project) => project.id === projectId)?.name ?? projectId,
    quest: (taskId) => crewSources.tasks.find((task) => task.id === taskId)?.title ?? null,
  };
  const view = reportView(report.data, names);
  return (
    <AwayCard
      data-feature="away-report"
      duration={view.duration}
      stats={view.stats}
      facts={view.facts}
      isReportOpen={away.isReportOpen}
      onFullReport={away.toggleReport}
      onGotIt={() => {
        away.dismissReport();
        onClose();
      }}
    >
      <AwayReport problems={view.problems} finished={view.finished} decisions={view.decisions} acts={view.acts} needsYou={view.needsYou} underWay={view.underWay} changes={away.changes} />
    </AwayCard>
  );
}
