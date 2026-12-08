import { DialogueFrame } from "../dialogue-frame";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { FactList, type CardFact } from "./fact-list";

type RunCardProps = {
  persona: string;
  asker: string;
  command: string;
  facts: readonly CardFact[];
  onCopy: () => void;
  onSkip: () => void;
  onRun: () => void;
};

export function RunCard({ persona, asker, command, facts, onCopy, onSkip, onRun }: RunCardProps) {
  return (
    <DialogueFrame>
      <CardHeader persona={persona} state="waiting" title={asker} />
      <div className="flex items-center gap-2 rounded-control bg-sunk py-1 pr-1 pl-3 font-mono text-xs leading-relaxed">
        <span className="min-w-0 flex-1 wrap-anywhere">{command}</span>
        <IconButton icon="copy" label="Copy" onClick={onCopy} />
      </div>
      <FactList facts={facts} />
      <CardFoot>
        <TextButton onClick={onSkip}>Skip</TextButton>
        <span className="flex-1" />
        <Keycap icon="play" onClick={onRun}>
          Run
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
