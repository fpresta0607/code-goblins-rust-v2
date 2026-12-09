import type { IconName } from "../Icon";
import { PickList } from "./pick-list";

export type SlashItem = { id: string; name: string; detail: string } & ({ icon: IconName } | { persona: string });

export const MENU_PANEL_CLASSES = "max-h-slash-menu overflow-auto rounded-surface bg-surface p-1";

type SlashMenuProps = {
  id?: string;
  items: readonly SlashItem[];
  activeId: string;
  onPick: (id: string) => void;
};

export function SlashMenu({ id, items, activeId, onPick }: SlashMenuProps) {
  return (
    <div data-feature="slash-menu" className={MENU_PANEL_CLASSES}>
      <PickList id={id} label="Skills and commands" items={items} activeId={activeId} onPick={onPick} />
    </div>
  );
}
