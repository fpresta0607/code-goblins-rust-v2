import type { HTMLAttributes } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { CardPager } from "./card-pager";
import { FactList, type CardFact } from "./fact-list";

type RunCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  persona: string;
  asker: string;
  command: string;
  facts: readonly CardFact[];
  pager?: { position: number; total: number; onPositionChange: (position: number) => void };
  isBusy?: boolean;
  onCopy: () => void;
  onSkip: () => void;
  onRun?: () => void;
};

export function RunCard({ persona, asker, command, facts, pager, isBusy = false, onCopy, onSkip, onRun, "data-feature": feature }: RunCardProps) {
  return (
    <DialogueFrame data-feature={feature}>
      <CardHeader persona={persona} state="waiting" title={asker} />
      <div className="flex items-center gap-2 rounded-control bg-sunk py-1 pr-1 pl-3 font-mono text-xs leading-relaxed">
        <span className="min-w-0 flex-1 wrap-anywhere">{command}</span>
        <IconButton icon="copy" label="Copy" onClick={onCopy} />
      </div>
      <FactList facts={facts} />
      <CardFoot>
        {pager && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <TextButton disabled={isBusy} onClick={onSkip}>
          Skip
        </TextButton>
        <span className="flex-1" />
        <Keycap icon="play" disabled={isBusy || !onRun} onClick={onRun}>
          Run
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
