import { joinClasses } from "./join-classes";
import { LoadLine } from "./load-line";
import type { Loadable } from "./loadable";
import { PickList } from "./pick-list";
import { MENU_PANEL_CLASSES, type SlashItem } from "./slash-menu";
import { StateLine } from "./state-line";

type MentionMenuProps = {
  id?: string;
  goblinsId?: string;
  files: Loadable<readonly string[]>;
  goblins: readonly SlashItem[];
  items: readonly SlashItem[];
  activeId: string;
  onPick: (id: string) => void;
  onRetry: () => void;
};

export function MentionMenu({ id, goblinsId, files, goblins, items, activeId, onPick, onRetry }: MentionMenuProps) {
  return (
    <div data-feature="mention-menu" className={joinClasses(MENU_PANEL_CLASSES, "grid gap-2")}>
      {goblins.length > 0 && <PickList id={goblinsId} data-feature="goblin-mentions" label="Goblins" items={goblins} activeId={activeId} onPick={onPick} />}
      {files.status !== "ready" ? (
        <div className="px-2">
          <LoadLine state={files} unavailable="Files are not reported yet" onRetry={onRetry} />
        </div>
      ) : items.length > 0 ? (
        <PickList id={id} label="Files" items={items} activeId={activeId} onPick={onPick} />
      ) : (
        goblins.length === 0 && (
          <div className="px-2">
            <StateLine kind="note" text="No matching files" />
          </div>
        )
      )}
    </div>
  );
}
