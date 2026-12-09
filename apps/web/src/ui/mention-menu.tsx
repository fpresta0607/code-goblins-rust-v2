import { LoadLine } from "./load-line";
import type { Loadable } from "./loadable";
import { PickList } from "./pick-list";
import { MENU_PANEL_CLASSES, type SlashItem } from "./slash-menu";
import { StateLine } from "./state-line";

type MentionMenuProps = {
  id?: string;
  files: Loadable<readonly string[]>;
  items: readonly SlashItem[];
  activeId: string;
  onPick: (path: string) => void;
  onRetry: () => void;
};

export function MentionMenu({ id, files, items, activeId, onPick, onRetry }: MentionMenuProps) {
  return (
    <div data-feature="mention-menu" className={MENU_PANEL_CLASSES}>
      {files.status !== "ready" ? (
        <div className="px-2">
          <LoadLine state={files} unavailable="Files are not reported yet" onRetry={onRetry} />
        </div>
      ) : items.length === 0 ? (
        <div className="px-2">
          <StateLine kind="note" text="No matching files" />
        </div>
      ) : (
        <PickList id={id} label="Files" items={items} activeId={activeId} onPick={onPick} />
      )}
    </div>
  );
}
