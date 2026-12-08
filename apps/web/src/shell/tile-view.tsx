import { CommandCenterTile } from "./command-center-tile";
import { GoblinTile } from "./goblin-tile";
import { LauncherTile } from "./launcher-tile";
import { SettingsTile } from "./settings-tile";
import type { Tile } from "./tile-layout";

/** One tile, whatever it shows. */
export function TileView({ tile }: { tile: Tile }) {
  const { content } = tile;
  switch (content.kind) {
    case "goblin":
      return <GoblinTile tileId={tile.id} chatId={content.chatId} />;
    case "command-center":
      return <CommandCenterTile tileId={tile.id} />;
    case "settings":
      return <SettingsTile tileId={tile.id} />;
    case "launcher":
      return <LauncherTile tile={tile} content={content} />;
  }
}
