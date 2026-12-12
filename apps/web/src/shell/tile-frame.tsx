import type { KeyboardEvent, ReactNode } from "react";
import type { FeatureMark } from "../feature-map";
import { IconButton } from "../ui/icon-button";
import { Tile } from "../ui/tile";
import { PhoneTopBar } from "./phone-top-bar";
import { useShell } from "./shell-context";
import { SWAP_KEYSHORTCUTS } from "./tile-swap";
import { useTileSwap } from "./use-tile-swap";

type TileFrameProps = {
  tileId: string;
  "data-feature": FeatureMark;
  lead: ReactNode;
  name: string;
  heading?: ReactNode;
  detail?: ReactNode;
  meter?: ReactNode;
  action?: ReactNode;
  hasNewTile?: boolean;
  children: ReactNode;
  footer?: ReactNode;
  onKeyDown?: (event: KeyboardEvent<HTMLElement>) => void;
};

/** A tile's one thin title line on the desktop, and the top bar of the focused pane on a phone. */
export function TileFrame({ tileId, "data-feature": feature, lead, name, heading, detail, meter, action, hasNewTile = true, children, footer, onKeyDown }: TileFrameProps) {
  const { isPhone, tiles, showHome } = useShell();
  const swap = useTileSwap(tileId, tiles);
  if (isPhone) {
    return (
      <div className={feature === "goblin" ? "goblin-wall flex min-h-0 flex-1 flex-col" : "contents"}>
        <PhoneTopBar lead={lead} name={name} heading={heading} detail={detail} onBack={showHome} />
        <div data-feature={feature} className="min-h-0 flex-1 overflow-auto">{children}</div>
        {footer}
      </div>
    );
  }
  const isMaximized = tiles.layout.maximizedId === tileId;
  return (
    <Tile
      tileId={tileId}
      data-feature={feature}
      aria-keyshortcuts={tiles.canSwap ? SWAP_KEYSHORTCUTS : isMaximized ? "Escape" : undefined}
      titleDrag={swap.titleDrag}
      isDropTarget={swap.isDropTarget}
      onKeyDown={(event) => {
        swap.onKeyDown?.(event);
        onKeyDown?.(event);
        if (event.key !== "Escape" || event.defaultPrevented || !isMaximized) return;
        event.preventDefault();
        tiles.toggleMaximized(tileId);
      }}
      lead={lead}
      name={name}
      heading={heading}
      detail={detail}
      action={
        <>
          {meter}
          {action}
          <IconButton icon={isMaximized ? "restore" : "maximize"} label={isMaximized ? "Restore" : "Maximize"} onClick={() => tiles.toggleMaximized(tileId)} />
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
