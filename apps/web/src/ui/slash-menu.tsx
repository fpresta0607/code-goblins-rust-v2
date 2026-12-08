import type { IconName } from "../Icon";
import { ResultRow } from "./result-row";

export type SlashItem = { id: string; icon: IconName; name: string; detail: string };

type SlashMenuProps = {
  items: readonly SlashItem[];
  activeId: string;
  onPick: (id: string) => void;
};

export function SlashMenu({ items, activeId, onPick }: SlashMenuProps) {
  return (
    <div role="listbox" aria-label="Skills and commands" className="grid gap-1 rounded-surface bg-surface p-1">
      {items.map((item) => (
        <ResultRow
          key={item.id}
          role="option"
          aria-selected={item.id === activeId}
          icon={item.icon}
          title={item.name}
          detail={item.detail}
          isActive={item.id === activeId}
          onClick={() => onPick(item.id)}
        />
      ))}
    </div>
  );
}
