import { useState } from "react";
import { AwayCard } from "../ui/cards/away-card";
import { AwayReport } from "../ui/cards/away-report";
import type { CardFact } from "../ui/cards/fact-list";
import type { Stat } from "../ui/stream/stat-group";
import { AWAY_ACTS, AWAY_DECISIONS, AWAY_FINISHED, AWAY_NEEDS, AWAY_UNDER_WAY } from "./card-fixtures";
import { noop } from "./fixtures";

type AwayCardFixtureProps = {
  stats: readonly Stat[];
  facts: readonly CardFact[];
  isInitiallyOpen?: boolean;
  initiallyChanged?: ReadonlyMap<number, string>;
  failure?: { seq: number; message: string };
};

export function AwayCardFixture({ stats, facts, isInitiallyOpen = false, initiallyChanged = new Map(), failure }: AwayCardFixtureProps) {
  const [isReportOpen, setIsReportOpen] = useState(isInitiallyOpen);
  const [changed, setChanged] = useState(initiallyChanged);
  return (
    <AwayCard duration="3h 12m" stats={stats} facts={facts} isReportOpen={isReportOpen} onFullReport={() => setIsReportOpen(!isReportOpen)} onGotIt={noop}>
      <AwayReport
        problems={[]}
        finished={AWAY_FINISHED}
        decisions={AWAY_DECISIONS}
        acts={AWAY_ACTS}
        needsYou={AWAY_NEEDS}
        underWay={AWAY_UNDER_WAY}
        changes={{ changed, isBusy: false, failure: failure ?? null, onChange: (seq, text) => setChanged(new Map(changed).set(seq, text)) }}
      />
    </AwayCard>
  );
}
