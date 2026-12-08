import type { ReactNode } from "react";
import { IconButton } from "./icon-button";

type TileProps = {
  lead: ReactNode;
  name: string;
  detail?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
  footer?: ReactNode;
  onNewTile?: () => void;
  onClose: () => void;
};

export function Tile({ lead, name, detail, action, children, footer, onNewTile, onClose }: TileProps) {
  return (
    <section aria-label={name} className="wall-tile grid grid-tile min-h-0 min-w-tile">
      <header className="flex items-center gap-2 pr-2 pl-3">
        <span className="grid flex-none place-items-center text-muted">{lead}</span>
        <h2 className="font-semibold">{name}</h2>
        {detail && <span className="inline-flex items-center gap-1 text-xs text-muted">{detail}</span>}
        <span className="flex-1" />
        {action}
        {onNewTile && <IconButton icon="plus" label="New tile" onClick={onNewTile} />}
        <IconButton icon="close" label="Close tile" onClick={onClose} />
      </header>
      <div className="min-h-0 overflow-auto">{children}</div>
      {footer}
    </section>
  );
}
