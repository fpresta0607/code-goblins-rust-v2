import { useId, type HTMLAttributes, type ReactNode } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { StatGroup, type Stat } from "../stream/stat-group";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { FactList, type CardFact } from "./fact-list";

type AwayCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  duration: string;
  stats: readonly Stat[];
  facts: readonly CardFact[];
  isReportOpen: boolean;
  children: ReactNode;
  onFullReport: () => void;
  onGotIt: () => void;
};

export function AwayCard({ duration, stats, facts, isReportOpen, children, onFullReport, onGotIt, "data-feature": feature }: AwayCardProps) {
  const reportId = useId();
  return (
    <DialogueFrame role="group" aria-label="While you were away" data-feature={feature} className="w-setup max-w-full">
      <CardHeader persona="ceo" title="While you were away" meta={duration} />
      <StatGroup stats={stats} />
      {isReportOpen ? (
        <div id={reportId} role="region" aria-label="Full report" tabIndex={0} className="max-h-report overflow-y-auto">
          {children}
        </div>
      ) : (
        <FactList facts={facts} />
      )}
      <CardFoot>
        <TextButton aria-expanded={isReportOpen} aria-controls={isReportOpen ? reportId : undefined} onClick={onFullReport}>
          {isReportOpen ? "Summary" : "Full report"}
        </TextButton>
        <span className="flex-1" />
        <TextButton onClick={onGotIt}>Got it</TextButton>
      </CardFoot>
    </DialogueFrame>
  );
}
