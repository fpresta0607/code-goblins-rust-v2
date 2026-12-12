import type { HTMLAttributes, ReactNode } from "react";
import { IconButton } from "./icon-button";
import { joinClasses } from "./join-classes";

type TitleDrag = Pick<HTMLAttributes<HTMLElement>, "onMouseDown" | "onPointerDown" | "onPointerMove" | "onPointerUp" | "onPointerCancel">;

type TileProps = Pick<HTMLAttributes<HTMLElement>, "data-feature" | "onKeyDown" | "aria-keyshortcuts"> & {
  tileId?: string;
  lead: ReactNode;
  name: string;
  heading?: ReactNode;
  detail?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
  footer?: ReactNode;
  titleDrag?: TitleDrag;
  isDropTarget?: boolean;
  onNewTile?: () => void;
  onClose: () => void;
};

export function Tile({ tileId, lead, name, heading, detail, action, children, footer, titleDrag, isDropTarget = false, onNewTile, onClose, onKeyDown, "aria-keyshortcuts": keyShortcuts, "data-feature": feature }: TileProps) {
  return (
    <section
      aria-label={name}
      aria-keyshortcuts={keyShortcuts}
      data-feature={feature}
      data-tile-id={tileId}
      tabIndex={tileId === undefined ? undefined : -1}
      onKeyDown={onKeyDown}
      className={joinClasses("tile-focus relative grid grid-tile min-h-0 min-w-tile", feature === "goblin" && "goblin-wall")}
    >
      <header {...titleDrag} className={joinClasses("flex items-center gap-2 pt-2 pr-2 pl-3", titleDrag && "cursor-grab touch-none")}>
        <span className="grid flex-none place-items-center text-muted">{lead}</span>
        <h2 className="font-semibold">{heading ?? name}</h2>
        <span className="tile-detail text-xs text-muted">{detail}</span>
        {action}
        {onNewTile && <IconButton icon="plus" label="New tile" onClick={onNewTile} />}
        <IconButton icon="close" label="Close tile" onClick={onClose} />
      </header>
      <div className="min-h-0 overflow-auto">{children}</div>
      {footer}
      {isDropTarget && <div data-feature="tile-swap" aria-hidden="true" className="tile-drop pointer-events-none absolute inset-0" />}
    </section>
  );
}
