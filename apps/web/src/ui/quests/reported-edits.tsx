import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import type { EditsView } from "./edit-types";

type ReportedEditsProps = Pick<EditsView, "reported" | "moreReported">;

export function ReportedEdits({ reported, moreReported }: ReportedEditsProps) {
  return (
    <ListGroup label="Reported, unconfirmed" data-feature="quest-reported">
      {reported.map((report, index) => (
        <div key={index} className="flex flex-wrap items-baseline gap-x-3 gap-y-1 p-2 text-muted">
          <span className="min-w-0 flex-1 font-mono text-xs break-all">
            <bdi>{report.path}</bdi>
          </span>
          {report.goblin && (
            <span className="text-xs wrap-anywhere">
              <bdi>{report.goblin}</bdi>
            </span>
          )}
        </div>
      ))}
      {moreReported > 0 && <StateLine kind="note" text={`${moreReported} more`} />}
    </ListGroup>
  );
}
