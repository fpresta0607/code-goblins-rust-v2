import type { HTMLAttributes } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { HarnessMark } from "../harness-mark";
import { Keycap } from "../keycap";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { RadioOption } from "./radio-option";

export type CeoChoice = { id: string; name: string; harness: string; isRecommended?: boolean };

type SetupCeoCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  choices: Loadable<readonly CeoChoice[]>;
  selectedId: string | null;
  isSetUp?: boolean;
  canStart: boolean;
  failure?: string;
  onSelect: (id: string) => void;
  onRetry?: () => void;
  onBack: () => void;
  onStart: () => void;
};

export function SetupCeoCard({ choices, selectedId, isSetUp = false, canStart, failure, onSelect, onRetry, onBack, onStart, "data-feature": feature }: SetupCeoCardProps) {
  return (
    <DialogueFrame data-feature={feature} className="w-setup max-w-full">
      <CardHeader persona="ceo" title="Last, who runs your CEO" meta="3 of 3" />
      {isSetUp ? (
        <StateLine kind="note" text="Set up, not started" />
      ) : (
        <Loaded state={choices} unavailable="Agents are not reported yet" onRetry={onRetry}>
          {(list) =>
            list.length === 0 ? (
              <StateLine kind="note" text="No agent can run the CEO yet" />
            ) : (
              <div role="radiogroup" aria-label="Who runs your CEO" className="grid gap-1">
                {list.map((choice) => (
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
            )
          }
        </Loaded>
      )}
      {failure && <StateLine kind="error" text={failure} />}
      <CardFoot>
        <TextButton onClick={onBack}>Back</TextButton>
        <span className="flex-1" />
        <Keycap icon="play" disabled={!canStart || (!isSetUp && selectedId === null)} onClick={onStart}>
          Start
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
