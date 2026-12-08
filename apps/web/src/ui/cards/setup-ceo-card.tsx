import { DialogueFrame } from "../dialogue-frame";
import { HarnessMark } from "../harness-mark";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { RadioOption } from "./radio-option";

export type CeoChoice = { id: string; name: string; harness: string; isRecommended?: boolean };

type SetupCeoCardProps = {
  choices: readonly CeoChoice[];
  selectedId: string;
  onSelect: (id: string) => void;
  onBack: () => void;
  onStart: () => void;
};

export function SetupCeoCard({ choices, selectedId, onSelect, onBack, onStart }: SetupCeoCardProps) {
  return (
    <DialogueFrame>
      <CardHeader persona="ceo" title="Last, who runs your CEO" meta="3 of 3" />
      <div role="radiogroup" aria-label="Who runs your CEO" className="grid gap-1">
        {choices.map((choice) => (
          <RadioOption
            key={choice.id}
            label={choice.name}
            lead={<HarnessMark harness={choice.harness} className="size-icon-md text-text" />}
            note={choice.isRecommended ? "recommended" : undefined}
            isChecked={choice.id === selectedId}
            onSelect={() => onSelect(choice.id)}
          />
        ))}
      </div>
      <CardFoot>
        <TextButton onClick={onBack}>Back</TextButton>
        <span className="flex-1" />
        <Keycap icon="play" onClick={onStart}>
          Start
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
