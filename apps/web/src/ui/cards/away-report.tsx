import { ListGroup } from "../list-group";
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
  problems: readonly CardFact[];
  finished: readonly ReportLine[];
  decisions: readonly DecisionLine[];
  acts: readonly ReportLine[];
  needsYou: readonly ReportLine[];
  underWay: readonly ReportLine[];
  changes: DecisionChanges;
};

export function AwayReport({ problems, finished, decisions, acts, needsYou, underWay, changes }: AwayReportProps) {
  return (
    <div className="grid gap-4">
      {problems.length > 0 && <FactList facts={problems} />}
      {finished.length > 0 && (
        <ListGroup label="Finished">
          <ul className="grid gap-2">
            {finished.map((line) => <ReportRow key={line.id} line={line} />)}
          </ul>
        </ListGroup>
      )}
      {decisions.length + acts.length > 0 && (
        <ListGroup label="Decided">
          <ul className="grid gap-2">
            {decisions.map((decision) => (
              <DecisionRow
                key={decision.seq}
                decision={decision}
                changed={changes.changed.get(decision.seq) ?? decision.changedTo ?? undefined}
                isBusy={changes.isBusy}
                failure={changes.failure?.seq === decision.seq ? changes.failure.message : ""}
                onChange={(text) => changes.onChange(decision.seq, text)}
              />
            ))}
            {acts.map((line) => <ReportRow key={line.id} line={line} />)}
          </ul>
        </ListGroup>
      )}
      {needsYou.length > 0 && (
        <ListGroup label="Needs you">
          <ul className="grid gap-2">
            {needsYou.map((line) => <ReportRow key={line.id} line={line} />)}
          </ul>
        </ListGroup>
      )}
      {underWay.length > 0 && (
        <ListGroup label="Under way">
          <ul className="grid gap-2">
            {underWay.map((line) => <ReportRow key={line.id} line={line} />)}
          </ul>
        </ListGroup>
      )}
      <ListGroup label="Spent">
        <StateLine kind="note" text="Not reported" />
      </ListGroup>
    </div>
  );
}
