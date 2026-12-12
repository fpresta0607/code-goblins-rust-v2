import { Icon } from "../Icon";
import { Goblin } from "./goblin";
import { HarnessMark } from "./harness-mark";
import { joinClasses } from "./join-classes";

type StageRowProps = {
  persona: string;
  title: string;
  goblinName: string;
  harness: string;
  model: string;
  skillCount: number;
  connectorCount: number;
  isOpen?: boolean;
  onSelect: () => void;
};

export function StageRow({ persona, title, goblinName, harness, model, skillCount, connectorCount, isOpen = false, onSelect }: StageRowProps) {
  return (
    <button type="button" onClick={onSelect} aria-current={isOpen ? "true" : undefined} className="flex w-full items-start gap-3 rounded-control text-left">
      <Goblin persona={persona} state="idle" size="md" isChosen={isOpen} />
      <span className="min-w-0 pt-1">
        <span className="block leading-snug font-semibold">{title}</span>
        <span className="flex flex-wrap items-center gap-1 text-xs wrap-anywhere text-muted">
          {goblinName}
          <HarnessMark harness={harness} className="size-3" />
          {model}
        </span>
      </span>
      <span className="ml-auto flex items-center gap-1 pt-1 text-xs text-muted">
        {skillCount > 0 && (
          <>
            <Icon name="spark" className="size-3" />
            {skillCount}
          </>
        )}
        {connectorCount > 0 && (
          <>
            <Icon name="plug" className={joinClasses("size-3", skillCount > 0 && "ml-2")} />
            {connectorCount}
          </>
        )}
      </span>
    </button>
  );
}
