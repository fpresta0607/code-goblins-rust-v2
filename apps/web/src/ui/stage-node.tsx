import { CheckBlocks } from "./check-blocks";
import type { CheckResult } from "./check-result";
import { Goblin } from "./goblin";
import type { GoblinState } from "./goblin-art";
import { joinClasses } from "./join-classes";
import type { Loadable } from "./loadable";
import { StateMark } from "./state-mark";

export type MapStage = {
  id: string;
  name: string;
  persona: string;
  state: GoblinState;
  checks: Loadable<readonly { result: CheckResult }[]>;
};

type StageNodeProps = {
  stage: MapStage;
  isOpen: boolean;
  onSelect: () => void;
};

export function StageNode({ stage, isOpen, onSelect }: StageNodeProps) {
  return (
    <button
      type="button"
      onClick={onSelect}
      aria-current={isOpen ? "true" : undefined}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-surface px-3 py-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isOpen ? "bg-tint" : "bg-surface/70",
      )}
    >
      <Goblin persona={stage.persona} state={stage.state} size="md" />
      <span className="min-w-0">
        <span className="block leading-snug font-semibold">{stage.name}</span>
        <CheckBlocks checks={stage.checks} />
      </span>
      <span className="ml-auto grid place-items-center pl-1">
        <StateMark state={stage.state} />
      </span>
    </button>
  );
}
