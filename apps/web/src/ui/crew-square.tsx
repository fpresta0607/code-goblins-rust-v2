import type { ReactNode } from "react";
import { Goblin } from "./goblin";
import { stateMarkKind, type GoblinState } from "./goblin-art";
import { StateMark } from "./state-mark";

export type CrewSquareProps = {
  persona: string;
  state: GoblinState;
  title: string;
  goblinName: string;
  step: string | null;
  label: string;
  face: ReactNode;
  index: number;
  isTabStop: boolean;
  onOpen: () => void;
  onFocus: () => void;
};

export function CrewSquare({ persona, state, title, goblinName, step, label, face, index, isTabStop, onOpen, onFocus }: CrewSquareProps) {
  const spoken = [stateMarkKind(state) ? `${label}, ${state}` : label, step].filter((part) => part !== null).join(", ");
  return (
    <button
      type="button"
      data-square={index}
      tabIndex={isTabStop ? 0 : -1}
      aria-label={spoken}
      onClick={onOpen}
      onFocus={onFocus}
      className="grid w-full min-w-0 content-start justify-normal gap-2 rounded-surface p-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none"
    >
      <span className="relative grid aspect-square w-full place-items-center overflow-hidden rounded-control bg-tint ring-1 ring-divider">
        {face ?? <Goblin persona={persona} state={state} size="lg" />}
      </span>
      <span className="grid min-w-0 gap-1">
        <span className="leading-snug font-semibold wrap-anywhere">{title}</span>
        <span className="flex h-portrait-sm min-w-0 items-center gap-2 text-xs text-muted">
          {face && <Goblin persona={persona} state={state} size="sm" />}
          <span className="min-w-0 wrap-anywhere">{goblinName}</span>
          <span className="ml-auto grid place-items-center pl-1">
            <StateMark state={state} />
          </span>
        </span>
        <span className="line-clamp-2 h-crew-step text-xs text-muted wrap-anywhere">{step}</span>
      </span>
    </button>
  );
}
