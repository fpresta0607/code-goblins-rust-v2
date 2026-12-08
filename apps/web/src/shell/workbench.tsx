import type { ReactNode } from "react";
import { Group, Panel, Separator } from "react-resizable-panels";
import { readToken } from "./read-token";
import { useShell } from "./shell-context";
import type { LayoutNode } from "./tile-layout";
import { TileSplit } from "./tile-split";

/** The CEO's conversation with its tiles to the right. A maximized tile fills the tile area, never the CEO. */
export function Workbench({ ceoColumn }: { ceoColumn: ReactNode }) {
  const { tiles } = useShell();
  const { root, maximizedId } = tiles.layout;
  const maximized = tiles.tiles.find((tile) => tile.id === maximizedId);
  const shown: LayoutNode | null = maximized ? { type: "tile", tile: maximized } : root;
  return (
    <Group id="workbench" orientation="horizontal">
      <Panel id="ceo" defaultSize="40%" minSize={readToken("--chat-tiled-min-width")}>
        {ceoColumn}
      </Panel>
      {shown && (
        <>
          <Separator className="tile-divider w-px" />
          <Panel id="tiles" defaultSize="60%" minSize={readToken("--tile-min-width")}>
            <TileSplit node={shown} />
          </Panel>
        </>
      )}
    </Group>
  );
}
