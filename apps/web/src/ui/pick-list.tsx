import type { MouseEvent } from "react";
import { ResultRow } from "./result-row";
import type { SlashItem } from "./slash-menu";

type PickListProps = {
  id?: string;
  label: string;
  items: readonly SlashItem[];
  activeId: string;
  onPick: (id: string) => void;
};

const keepFocusInField = (event: MouseEvent) => event.preventDefault();

export function PickList({ id, label, items, activeId, onPick }: PickListProps) {
  return (
    <div id={id} role="listbox" aria-label={label} className="grid gap-1">
      {items.map((item) => (
        <ResultRow
          key={item.id}
          role="option"
          aria-selected={item.id === activeId}
          icon={item.icon}
          title={item.name}
          detail={item.detail}
          isActive={item.id === activeId}
          onMouseDown={keepFocusInField}
          onClick={() => onPick(item.id)}
        />
      ))}
    </div>
  );
}
