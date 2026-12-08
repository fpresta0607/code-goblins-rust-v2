import { CommandCenterTile } from "./command-center-tile";
import { GoblinTile } from "./goblin-tile";
import { HelpTile } from "./help-tile";
import { LauncherTile } from "./launcher-tile";
import { QuestsTile } from "./quests-tile";
import { SettingsTile } from "./settings-tile";
import type { Tile } from "./tile-layout";
import { UsageTile } from "./usage-tile";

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
    case "help":
      return <HelpTile tileId={tile.id} />;
    case "usage":
      return <UsageTile tileId={tile.id} chatId={content.chatId} />;
    case "quests":
      return <QuestsTile tileId={tile.id} questId={content.questId} />;
    case "launcher":
      return <LauncherTile tile={tile} content={content} />;
  }
}
