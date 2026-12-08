import type { ReactNode } from "react";
import type { FeatureMark } from "../feature-map";
import { IconButton } from "../ui/icon-button";
import { Tile } from "../ui/tile";
import { PhoneTopBar } from "./phone-top-bar";
import { useShell } from "./shell-context";

type TileFrameProps = {
  tileId: string;
  "data-feature": FeatureMark;
  lead: ReactNode;
  name: string;
  detail?: ReactNode;
  meter?: ReactNode;
  action?: ReactNode;
  hasNewTile?: boolean;
  children: ReactNode;
  footer?: ReactNode;
};

/** A tile's one thin title line on the desktop, and the top bar of the focused pane on a phone. */
export function TileFrame({ tileId, "data-feature": feature, lead, name, detail, meter, action, hasNewTile = true, children, footer }: TileFrameProps) {
  const { isPhone, tiles, showHome } = useShell();
  if (isPhone) {
    return (
      <>
        <PhoneTopBar lead={lead} name={name} detail={detail} onBack={showHome} />
        <div data-feature={feature} className="min-h-0 flex-1 overflow-auto">{children}</div>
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
      data-feature={feature}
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
