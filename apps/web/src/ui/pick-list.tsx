import type { HTMLAttributes, MouseEvent } from "react";
import { ResultRow } from "./result-row";
import type { SlashItem } from "./slash-menu";

type PickListProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  id?: string;
  label: string;
  items: readonly SlashItem[];
  activeId: string;
  onPick: (id: string) => void;
};

const keepFocusInField = (event: MouseEvent) => event.preventDefault();

export function PickList({ id, label, items, activeId, onPick, "data-feature": feature }: PickListProps) {
  return (
    <div id={id} role="listbox" aria-label={label} data-feature={feature} className="grid gap-1">
      {items.map((item) => (
        <ResultRow
          key={item.id}
          role="option"
          aria-selected={item.id === activeId}
          {...("persona" in item ? { persona: item.persona } : { icon: item.icon })}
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
