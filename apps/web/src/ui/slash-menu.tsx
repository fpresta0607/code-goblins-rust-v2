import type { IconName } from "../Icon";
import { ResultRow } from "./result-row";

export type SlashItem = { id: string; icon: IconName; name: string; detail: string };

type SlashMenuProps = {
  id?: string;
  items: readonly SlashItem[];
  activeId: string;
  onPick: (id: string) => void;
};

export function SlashMenu({ id, items, activeId, onPick }: SlashMenuProps) {
  return (
    <div id={id} role="listbox" aria-label="Skills and commands" className="grid max-h-slash-menu gap-1 overflow-auto rounded-surface bg-surface p-1">
      {items.map((item) => (
        <ResultRow
          key={item.id}
          role="option"
          aria-selected={item.id === activeId}
          icon={item.icon}
          title={item.name}
          detail={item.detail}
          isActive={item.id === activeId}
          // The field keeps the focus, so typing goes on while the menu is open.
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onPick(item.id)}
        />
      ))}
    </div>
  );
}
