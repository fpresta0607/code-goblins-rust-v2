import { useRef, type KeyboardEvent } from "react";
import { Icon } from "../../Icon";
import { IconButton } from "../icon-button";
import { ListGroup } from "../list-group";
import { ResultRow } from "../result-row";
import { TextButton } from "../text-button";
import type { TabRowView } from "./browser-types";

type TabListProps = {
  rows: readonly TabRowView[];
  canOpenTab: boolean;
  onShow: (id: string) => void;
  onCloseTab: (id: string) => void;
  onNewTab: () => void;
  onLeave: () => void;
};

export function TabList({ rows, canOpenTab, onShow, onCloseTab, onNewTab, onLeave }: TabListProps) {
  const listRef = useRef<HTMLDivElement>(null);
  const leaveOnEscape = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    onLeave();
  };
  return (
    <div ref={listRef} data-feature="browser-tabs" tabIndex={-1} onKeyDown={leaveOnEscape} className="grid flex-none content-start gap-2 px-4 pt-2 pb-4">
      <ListGroup label="Tabs">
        {rows.length === 0 && <p className="text-muted">No tabs open</p>}
        {rows.map((row) => (
          <div key={row.id} className="flex min-w-0 items-center gap-1">
            <div className="min-w-0 flex-1">
              <ResultRow
                {...(row.owner.kind === "goblin" ? { persona: row.owner.persona } : { icon: "globe" as const })}
                title={row.title}
                detail={
                  <>
                    <span className="flex-none font-semibold">{row.owner.kind === "goblin" ? row.owner.name : "You"}</span>
                    <span className="min-w-0 wrap-anywhere">{row.address}</span>
                  </>
                }
                isActive={row.isShown}
                aria-current={row.isShown ? "page" : undefined}
                autoFocus={row.isShown}
                onClick={() => onShow(row.id)}
              />
            </div>
            {row.owner.kind === "you" && (
              <IconButton
                icon="close"
                label={`Close ${row.title}`}
                onClick={() => {
                  onCloseTab(row.id);
                  listRef.current?.focus();
                }}
              />
            )}
          </div>
        ))}
      </ListGroup>
      <div>
        <TextButton disabled={!canOpenTab} onClick={onNewTab}>
          <span className="flex items-center gap-2">
            <Icon name="plus" className="flex-none" />
            New tab
          </span>
        </TextButton>
      </div>
    </div>
  );
}
