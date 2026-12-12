import { useState } from "react";
import type { CeoChoice, CeoRunner, InstalledAgent } from "../../settings-api";
import { RadioOption } from "../cards/radio-option";
import { emptyPanel, type NextSteps } from "../empty-panels";
import { EmptyState } from "../empty-state";
import { HarnessMark } from "../harness-mark";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { SettingRow } from "../setting-row";
import { settingRow } from "../settings-sections";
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

/** The agent and model that run the CEO. The control opens the choices when the engine offers them. */
export function CeoSection({ ceo, choices, agents, failure, steps, onChoose, onRetry }: CeoSectionProps) {
  const [isOpen, setIsOpen] = useState(false);
  const runnerRow = settingRow("ceo-runner");
  const offered = choices.status === "ready" && choices.data.length > 0 ? choices.data : null;
  if (ceo.status === "ready" && ceo.data === null && !failure) return <EmptyState {...emptyPanel("ceo-runner", steps)} />;
  return (
    <>
      <Loaded state={ceo} unavailable="The CEO is not reported yet" onRetry={onRetry}>
        {(runner) => {
          if (!runner) return null;
          const name = agents.find((agent) => agent.id === runner.harness)?.name ?? runner.harness.replace(/[_-]+/g, " ");
          const current = (
            <>
              <HarnessMark harness={runner.harness} className="size-icon-md text-text" />
              <span className="font-semibold">{name}</span>
              <span className="text-muted">{runner.model ?? "default model"}</span>
            </>
          );
          return (
            <>
              <SettingRow {...runnerRow}>
                {offered ? (
                  <button
                    type="button"
                    aria-expanded={isOpen}
                    onClick={() => setIsOpen((open) => !open)}
                    className="flex h-control-md items-center gap-2 rounded-control px-2 transition-colors hover:bg-tint aria-expanded:bg-tint motion-reduce:transition-none"
                  >
                    {current}
                  </button>
                ) : (
                  <span className="flex items-center gap-2 px-2">{current}</span>
                )}
              </SettingRow>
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
