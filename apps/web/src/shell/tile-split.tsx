import { Fragment } from "react";
import { Group, Panel, Separator } from "react-resizable-panels";
import { readToken } from "./read-token";
import type { LayoutNode } from "./tile-layout";
import { TileView } from "./tile-view";

const nodeId = (node: LayoutNode) => (node.type === "tile" ? node.tile.id : node.id);

/** A tile, or a row or column of tiles with a draggable divider between each pair. */
export function TileSplit({ node }: { node: LayoutNode }) {
  if (node.type === "tile") {
    return (
      <div className="grid h-full min-h-0 min-w-0">
        <TileView tile={node.tile} />
      </div>
    );
  }
  const isRow = node.direction === "right";
  const minSize = readToken(isRow ? "--tile-min-width" : "--tile-min-height");
  return (
    <Group id={node.id} orientation={isRow ? "horizontal" : "vertical"}>
      {node.children.map((child, index) => (
        <Fragment key={nodeId(child)}>
          {index > 0 && <Separator className={isRow ? "tile-divider w-px" : "tile-divider h-px"} />}
          <Panel id={nodeId(child)} minSize={minSize}>
            <TileSplit node={child} />
          </Panel>
        </Fragment>
      ))}
    </Group>
  );
}
