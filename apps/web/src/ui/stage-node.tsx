import { CheckBlocks } from "./check-blocks";
import type { CheckResult } from "./check-result";
import { Goblin } from "./goblin";
import type { GoblinState } from "./goblin-art";
import { joinClasses } from "./join-classes";
import type { Loadable } from "./loadable";
import type { StageDirection } from "./stage-graph";
import { StateMark } from "./state-mark";

export type MapStage = {
  id: string;
  name: string;
  persona: string;
  goblin?: string;
  state: GoblinState;
  isReached: boolean;
  checks: Loadable<readonly { result: CheckResult }[]>;
};

type StageNodeProps = {
  stage: MapStage;
  direction: StageDirection;
  isOpen: boolean;
  onSelect: () => void;
};

const FADE = "transition-opacity motion-reduce:transition-none";

export function StageNode({ stage, direction, isOpen, onSelect }: StageNodeProps) {
  const isAcross = direction === "across";
  return (
    <button
      type="button"
      data-feature="quest-stage"
      onClick={onSelect}
      aria-current={isOpen ? "true" : undefined}
      className={joinClasses("rounded-control", isAcross ? "grid w-full grid-cols-1 justify-items-center gap-1 px-1 text-center" : "flex w-full items-start gap-3 text-left")}
    >
      <span className={joinClasses("min-w-0", !isAcross && "pt-1")}>
        <span className={joinClasses("block leading-snug font-semibold", !stage.isReached && "text-muted")}>{stage.name}</span>
        <CheckBlocks checks={stage.checks} isCentered={isAcross} />
      </span>
      <span className="relative order-first flex-none">
        <Goblin persona={stage.persona} state={stage.state} size="md" label={stage.goblin} isChosen={isOpen} className={joinClasses(FADE, !stage.isReached && "opacity-60")} />
        <span className="absolute -top-1 -right-2 grid place-items-center">
          <StateMark state={stage.state} />
        </span>
      </span>
    </button>
  );
}
