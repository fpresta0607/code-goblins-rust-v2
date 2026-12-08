import type { ReactNode } from "react";
import { IconButton } from "../ui/icon-button";
import { Tile } from "../ui/tile";
import { PhoneTopBar } from "./phone-top-bar";
import { useShell } from "./shell-context";

type TileFrameProps = {
  tileId: string;
  lead: ReactNode;
  name: string;
  detail?: ReactNode;
  /** A reading that belongs to the tile's title line, such as a goblin's context gauge. The phone's top bar has no room for it. */
  meter?: ReactNode;
  action?: ReactNode;
  hasNewTile?: boolean;
  children: ReactNode;
  footer?: ReactNode;
};

/** A tile's one thin title line on the desktop, and the top bar of the focused pane on a phone. */
export function TileFrame({ tileId, lead, name, detail, meter, action, hasNewTile = true, children, footer }: TileFrameProps) {
  const { isPhone, tiles, showHome } = useShell();
  if (isPhone) {
    return (
      <>
        <PhoneTopBar lead={lead} name={name} detail={detail} onBack={showHome} />
        <div className="min-h-0 flex-1 overflow-auto">{children}</div>
        {footer}
      </>
    );
  }
  const isMaximized = tiles.layout.maximizedId === tileId;
  const maximize = tiles.tiles.length > 1 && (
    <IconButton icon={isMaximized ? "restore" : "maximize"} label={isMaximized ? "Restore" : "Maximize"} onClick={() => tiles.toggleMaximized(tileId)} />
  );
  return (
    <Tile
      lead={lead}
      name={name}
      detail={detail}
      action={
        <>
          {meter}
          {action ?? maximize}
        </>
      }
      onNewTile={hasNewTile ? () => tiles.openLauncher(tileId) : undefined}
      onClose={() => tiles.close(tileId)}
      footer={footer}
    >
      {children}
    </Tile>
  );
}
