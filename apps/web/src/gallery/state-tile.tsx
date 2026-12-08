import type { ReactNode } from "react";
import { Icon, type IconName } from "../Icon";
import { PanelBody } from "../ui/panel-body";
import { Tile } from "../ui/tile";
import { noop } from "./fixtures";

type StateTileProps = {
  icon: IconName;
  name: string;
  /** Names the state the tile shows. */
  detail: string;
  /** For a body that brings its own padding. */
  isBare?: boolean;
  children: ReactNode;
};

/** One tile showing one state of a screen. */
export function StateTile({ icon, name, detail, isBare = false, children }: StateTileProps) {
  return (
    <div role="group" aria-label={`${name}: ${detail}`} className="grid content-start overflow-hidden rounded-surface ring-1 ring-divider">
      <Tile lead={<Icon name={icon} />} name={name} detail={detail} onClose={noop}>
        {isBare ? children : <PanelBody>{children}</PanelBody>}
      </Tile>
    </div>
  );
}
