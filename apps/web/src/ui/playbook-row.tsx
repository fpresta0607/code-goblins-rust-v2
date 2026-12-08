import { Icon } from "../Icon";
import { Goblin } from "./goblin";
import { joinClasses } from "./join-classes";

type PlaybookRowProps = {
  name: string;
  detail: string;
  personas: readonly string[];
  isOpen?: boolean;
  onSelect: () => void;
};

export function PlaybookRow({ name, detail, personas, isOpen = false, onSelect }: PlaybookRowProps) {
  return (
    <button
      type="button"
      onClick={onSelect}
      aria-current={isOpen ? "true" : undefined}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-control p-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isOpen && "bg-tint",
      )}
    >
      <Icon name="list" className="mx-1 text-muted" />
      <span className="min-w-0">
        <span className="block leading-snug font-semibold">{name}</span>
        <span className="block text-xs text-muted">{detail}</span>
      </span>
      <span className="ml-auto flex">
        {personas.map((persona, index) => (
          <Goblin key={`${persona}-${index}`} persona={persona} state="idle" size="sm" className={index > 0 ? "-ml-1" : undefined} />
        ))}
      </span>
    </button>
  );
}
