import type { HTMLAttributes, ReactNode } from "react";
import { Goblin } from "./goblin";
import { stateMarkKind, type GoblinState } from "./goblin-art";
import { joinClasses } from "./join-classes";
import { StateMark } from "./state-mark";

type CrewRowProps = Pick<HTMLAttributes<HTMLButtonElement>, "data-feature"> & {
  persona: string;
  state: GoblinState;
  title: string;
  label?: string;
  detail: ReactNode;
  hasQuest?: boolean;
  isOpen?: boolean;
  isExpanded?: boolean;
  isLive?: boolean;
  isCollapsed?: boolean;
  onSelect?: () => void;
};

function spokenName(label: string | undefined, title: string, state: GoblinState, isCollapsed: boolean): string | undefined {
  if (label !== undefined) return stateMarkKind(state) ? `${label}, ${state}` : label;
  return isCollapsed ? title : undefined;
}

export function CrewRow({ persona, state, title, label, detail, hasQuest, isOpen = false, isExpanded, isLive = false, isCollapsed = false, onSelect, "data-feature": feature }: CrewRowProps) {
  return (
    <button
      type="button"
      data-feature={feature}
      data-tour-quest={hasQuest && isCollapsed ? "" : undefined}
      onClick={onSelect}
      aria-current={isOpen ? "true" : undefined}
      aria-expanded={isExpanded}
      aria-label={spokenName(label, title, state, isCollapsed)}
      title={isCollapsed ? title : undefined}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-control p-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isOpen && "bg-tint",
        isCollapsed && "justify-center px-0 py-1",
      )}
    >
      <Goblin persona={persona} state={state} size="md" isLive={isLive} />
      {!isCollapsed && (
        <>
          <span className="min-w-0">
            <span data-tour-quest={hasQuest ? "" : undefined} className="block leading-snug font-semibold">{title}</span>
            <span className="flex items-center gap-1 text-xs whitespace-nowrap text-muted">{detail}</span>
          </span>
          <span className="ml-auto grid place-items-center pl-1">
            <StateMark state={state} />
          </span>
        </>
      )}
    </button>
  );
}
