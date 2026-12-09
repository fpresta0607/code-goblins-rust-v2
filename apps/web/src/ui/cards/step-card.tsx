import { Icon, type IconName } from "../../Icon";
import { DialogueFrame } from "../dialogue-frame";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { AccountLine } from "./account-line";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { FactList, type CardFact } from "./fact-list";

export type CardStep =
  | { kind: "text"; id: string; text: string; isDone: boolean; action?: { icon: IconName; label: string; onClick: () => void } }
  | { kind: "secret"; id: string; placeholder: string; value: string; onChange: (value: string) => void };

type StepCardProps = {
  persona: string;
  title: string;
  account?: { harness: string; name: string; detail: string };
  steps: readonly CardStep[];
  facts: readonly CardFact[];
  confirmLabel: string;
  onSkip: () => void;
  onConfirm: () => void;
};

export function StepCard({ persona, title, account, steps, facts, confirmLabel, onSkip, onConfirm }: StepCardProps) {
  return (
    <DialogueFrame>
      <CardHeader persona={persona} state="waiting" title={title} />
      {account && <AccountLine harness={account.harness} name={account.name} detail={account.detail} />}
      <ol className="grid gap-1">
        {steps.map((step, index) => (
          <li key={step.id} className="flex min-h-control-lg items-center gap-3">
            <span className="w-4 flex-none font-display text-lg leading-none text-muted">{index + 1}</span>
            {step.kind === "secret" ? (
              <div className="flex h-control-lg flex-1 items-center gap-2 rounded-control bg-sunk px-3 text-muted">
                <Icon name="key" />
                <input
                  type="password"
                  autoComplete="off"
                  aria-label={step.placeholder}
                  placeholder={step.placeholder}
                  value={step.value}
                  onChange={(event) => step.onChange(event.target.value)}
                  className="min-w-0 flex-1 text-text placeholder:text-muted"
                />
              </div>
            ) : (
              <>
                <span className={step.isDone ? "flex-1 text-muted" : "flex-1"}>{step.text}</span>
                {step.isDone && <Icon name="check" className="mr-2 text-working" />}
                {!step.isDone && step.action && <IconButton icon={step.action.icon} label={step.action.label} onClick={step.action.onClick} />}
              </>
            )}
          </li>
        ))}
      </ol>
      <FactList facts={facts} />
      <CardFoot>
        <TextButton onClick={onSkip}>Skip</TextButton>
        <span className="flex-1" />
        <Keycap icon="check" onClick={onConfirm}>
          {confirmLabel}
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
