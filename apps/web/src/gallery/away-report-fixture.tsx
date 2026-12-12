import { useState } from "react";
import { AwayReport } from "../ui/cards/away-report";
import type { CardFact } from "../ui/cards/fact-list";
import type { ReportLine } from "../ui/cards/report-row";
import { AWAY_ACTS, AWAY_DECISIONS, AWAY_FINISHED, AWAY_UNDER_WAY } from "./card-fixtures";
import { noop } from "./fixtures";

type AwayReportFixtureProps = {
  label: string;
  needsYou: readonly ReportLine[];
  problems?: readonly CardFact[];
  failure?: { seq: number; message: string };
  heldShows?: number;
};

export function AwayReportFixture({ label, needsYou, problems = [], failure, heldShows }: AwayReportFixtureProps) {
  const [changed, setChanged] = useState<ReadonlyMap<number, string>>(() => new Map());
  return (
    <div role="group" aria-label={label} className="flex h-scene bg-surface flex-col overflow-hidden rounded-surface ring-1 ring-divider">
      <AwayReport
        duration="3h 12m"
        problems={problems}
        needsYou={needsYou}
        finished={AWAY_FINISHED}
        decisions={AWAY_DECISIONS}
        acts={AWAY_ACTS}
        underWay={AWAY_UNDER_WAY}
        spent="USD 1.25. Cost unavailable for 2 turns."
        heldShows={heldShows ?? null}
        changes={{ changed, isBusy: false, failure: failure ?? null, onChange: (seq, text) => setChanged(new Map(changed).set(seq, text)) }}
        onOpenNeeds={noop}
        onClose={noop}
      />
    </div>
  );
}
