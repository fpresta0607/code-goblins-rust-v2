import { useId } from "react";
import { Icon, type IconName } from "../../Icon";
import { Goblin } from "../goblin";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { PixelHeading } from "../pixel-heading";
import { StateLine } from "../state-line";
import { DecisionRow, type DecisionLine } from "./decision-row";
import { FactList, type CardFact } from "./fact-list";
import { ReportRow, type ReportLine } from "./report-row";

export type DecisionChanges = {
  changed: ReadonlyMap<number, string>;
  isBusy: boolean;
  failure: { seq: number; message: string } | null;
  onChange: (seq: number, text: string) => void;
};

type AwayReportProps = {
  duration: string;
  problems: readonly CardFact[];
  needsYou: readonly ReportLine[];
  finished: readonly ReportLine[];
  decisions: readonly DecisionLine[];
  acts: readonly ReportLine[];
  underWay: readonly ReportLine[];
  spent: string;
  heldShows: number | null;
  changes: DecisionChanges;
  onOpenNeeds: () => void;
  onClose: () => void;
};

type Section = { key: string; icon: IconName; label: string; count: number };

export function AwayReport({ duration, problems, needsYou, finished, decisions, acts, underWay, spent, heldShows, changes, onOpenNeeds, onClose }: AwayReportProps) {
  const headingId = useId();
  const sections: readonly Section[] = [
    { key: "finished", icon: "check-double", label: "Finished", count: finished.length },
    { key: "decided", icon: "moon", label: "Decided", count: decisions.length + acts.length },
    { key: "under-way", icon: "play", label: "Under way", count: underWay.length },
  ];
  const rows = (key: string) => {
    if (key === "finished") return finished.map((line) => <ReportRow key={line.id} line={line} />);
    if (key === "under-way") return underWay.map((line) => <ReportRow key={line.id} line={line} />);
    return [
      ...decisions.map((decision) => (
        <DecisionRow
          key={decision.seq}
          decision={decision}
          changed={changes.changed.get(decision.seq) ?? decision.changedTo ?? undefined}
          isBusy={changes.isBusy}
          failure={changes.failure?.seq === decision.seq ? changes.failure.message : ""}
          onChange={(text) => changes.onChange(decision.seq, text)}
        />
      )),
      ...acts.map((line) => <ReportRow key={line.id} line={line} />),
    ];
  };

  return (
    <>
      <header className="flex flex-none items-center gap-3 px-6 pt-6 pb-4">
        <Goblin persona="ceo" state="idle" size="md" />
        <span className="grid min-w-0 flex-1 gap-1">
          <PixelHeading as="h2">Welcome back</PixelHeading>
          <span className="text-sm text-muted">Away for {duration}</span>
        </span>
        <IconButton icon="close" label="Close" onClick={onClose} />
      </header>
      <div className="grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-6 pb-6">
        {problems.length > 0 && <FactList facts={problems} />}
        <section aria-labelledby={`${headingId}-needs`} className="grid gap-3 rounded-surface bg-tint p-4">
          <div className="flex flex-wrap items-center gap-3">
            <h3 id={`${headingId}-needs`} className="flex items-center gap-2 text-md font-semibold">
              <Icon name="inbox" />
              Needs you
              <span className={needsYou.length > 0 ? "font-display text-lg leading-none text-waiting" : "font-display text-lg leading-none text-muted"}>{needsYou.length}</span>
            </h3>
            <span className="flex-1" />
            {needsYou.length > 0 && (
              <Keycap icon="inbox" onClick={onOpenNeeds}>
                Command Center
              </Keycap>
            )}
          </div>
          {needsYou.length > 0 ? (
            <ul className="grid gap-3">
              {needsYou.map((line) => (
                <ReportRow key={line.id} line={line} />
              ))}
            </ul>
          ) : (
            <p className="flex items-center gap-2 text-muted">
              <Icon name="check" />
              Nothing needs you
            </p>
          )}
        </section>
        {sections
          .filter((section) => section.count > 0)
          .map((section) => (
            <section key={section.key} aria-labelledby={`${headingId}-${section.key}`} className="grid gap-3">
              <h3 id={`${headingId}-${section.key}`} className="flex items-center gap-2 text-sm text-muted">
                <Icon name={section.icon} />
                {section.label}
                <span>{section.count}</span>
              </h3>
              <ul className="grid gap-3">{rows(section.key)}</ul>
            </section>
          ))}
        {heldShows !== null && (
          <p className="flex items-center gap-2 text-sm text-muted">
            <Icon name="images" />
            {heldShows === 1 ? "1 show held" : `${heldShows} shows held`}
          </p>
        )}
        <section aria-labelledby={`${headingId}-spent`} className="grid gap-2">
          <h3 id={`${headingId}-spent`} className="flex items-center gap-2 text-sm text-muted">
            <Icon name="gauge" />
            Spent
          </h3>
          <StateLine kind="note" text={spent} />
        </section>
      </div>
    </>
  );
}
