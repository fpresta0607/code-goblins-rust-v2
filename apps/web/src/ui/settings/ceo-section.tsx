import { useState } from "react";
import type { CeoChoice, CeoRunner, InstalledAgent } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { RadioOption } from "../cards/radio-option";
import { emptyPanel, type NextSteps } from "../empty-panels";
import { EmptyState } from "../empty-state";
import { HarnessMark } from "../harness-mark";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";

type CeoSectionProps = {
  ceo: Loadable<CeoRunner | null>;
  choices: Loadable<readonly CeoChoice[]>;
  /** Installed agents, to name the one that runs the CEO. */
  agents: readonly InstalledAgent[];
  failure?: string;
  steps?: NextSteps;
  onChoose: (choiceId: string) => void;
  onRetry: () => void;
};

/** The agent and model that run the CEO. The row opens to the choices when the engine offers them. */
export function CeoSection({ ceo, choices, agents, failure, steps, onChoose, onRetry }: CeoSectionProps) {
  const [isOpen, setIsOpen] = useState(false);
  const offered = choices.status === "ready" && choices.data.length > 0 ? choices.data : null;
  if (ceo.status === "ready" && ceo.data === null && !failure) return <EmptyState {...emptyPanel("ceo-runner", steps)} />;
  return (
    <>
      <Loaded state={ceo} unavailable="The CEO is not reported yet" onRetry={onRetry}>
        {(runner) => {
          if (!runner) return null;
          const name = agents.find((agent) => agent.id === runner.harness)?.name ?? runner.harness.replace(/[_-]+/g, " ");
          return (
            <>
              <AccountLine
                harness={runner.harness}
                name={name}
                detail={runner.model ?? "default model"}
                onSelect={offered ? () => setIsOpen((current) => !current) : undefined}
                isOpen={offered ? isOpen : undefined}
              />
              {offered && isOpen && (
                <div role="radiogroup" aria-label="Who runs your CEO" className="grid gap-1">
                  {offered.map((choice) => (
                    <RadioOption
                      key={choice.id}
                      label={choice.name}
                      lead={<HarnessMark harness={choice.harness} className="size-icon-md text-text" />}
                      note={choice.is_recommended ? "recommended" : undefined}
                      isChecked={choice.is_current}
                      onSelect={() => onChoose(choice.id)}
                    />
                  ))}
                </div>
              )}
            </>
          );
        }}
      </Loaded>
      {failure && <StateLine kind="error" text={failure} />}
    </>
  );
}
