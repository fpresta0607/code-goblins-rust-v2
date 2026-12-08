import { DialogueFrame } from "../dialogue-frame";
import { Keycap } from "../keycap";
import { StatGroup, type Stat } from "../stream/stat-group";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { FactList, type CardFact } from "./fact-list";

type AwayCardProps = {
  duration: string;
  stats: readonly Stat[];
  facts: readonly CardFact[];
  onFullReport: () => void;
  onGotIt: () => void;
};

export function AwayCard({ duration, stats, facts, onFullReport, onGotIt }: AwayCardProps) {
  return (
    <DialogueFrame>
      <CardHeader persona="ceo" state="afk" title="While you were away" meta={duration} />
      <StatGroup stats={stats} />
      <FactList facts={facts} />
      <CardFoot>
        <TextButton onClick={onFullReport}>Full report</TextButton>
        <span className="flex-1" />
        <Keycap icon="check" onClick={onGotIt}>
          Got it
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
