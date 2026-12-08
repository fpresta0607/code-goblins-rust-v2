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
    <button
      type="button"
      onClick={onSelect}
      aria-current={isOpen ? "true" : undefined}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-surface px-3 py-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isOpen ? "bg-tint" : "bg-surface/70",
      )}
    >
      <Goblin persona={persona} state="idle" size="md" />
      <span className="min-w-0">
        <span className="block leading-snug font-semibold">{title}</span>
        <span className="flex items-center gap-1 text-xs whitespace-nowrap text-muted">
          {goblinName}
          <HarnessMark harness={harness} className="size-3" />
          {model}
        </span>
      </span>
      <span className="ml-auto flex items-center gap-1 text-xs text-muted">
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
