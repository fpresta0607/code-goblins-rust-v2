import { ArtifactTile } from "./artifact-tile";
import { BrowserTile } from "./browser-tile";
import { CommandCenterTile } from "./command-center-tile";
import { ConnectionsTile } from "./connections-tile";
import { CrewTile } from "./crew-tile";
import { FilesTile } from "./files-tile";
import { GitTile } from "./git-tile";
import { GoblinTile } from "./goblin-tile";
import { HelpTile } from "./help-tile";
import { LauncherTile } from "./launcher-tile";
import { QuestsTile } from "./quests-tile";
import { SettingsTile } from "./settings-tile";
import { TerminalTile } from "./terminal-tile";
import type { Tile } from "./tile-layout";
import { UsageTile } from "./usage-tile";

/** One tile, whatever it shows. */
export function TileView({ tile }: { tile: Tile }) {
  const { content } = tile;
  switch (content.kind) {
    case "goblin":
      return <GoblinTile tileId={tile.id} chatId={content.chatId} />;
    case "artifact":
      return <ArtifactTile tileId={tile.id} view={content} />;
    case "crew":
      return <CrewTile tileId={tile.id} />;
    case "command-center":
      return <CommandCenterTile tileId={tile.id} />;
    case "settings":
      return <SettingsTile tileId={tile.id} section={content.section} />;
    case "help":
      return <HelpTile tileId={tile.id} />;
    case "usage":
      return <UsageTile tileId={tile.id} chatId={content.chatId} />;
    case "quests":
      return <QuestsTile tileId={tile.id} questId={content.questId} />;
    case "terminal":
      return <TerminalTile key={content.sessionId} tileId={tile.id} sessionId={content.sessionId} />;
    case "connections":
      return <ConnectionsTile tileId={tile.id} connectorId={content.connectorId} />;
    case "browser":
      return <BrowserTile tileId={tile.id} projectId={content.projectId} />;
    case "files":
      return <FilesTile key={content.projectId} tileId={tile.id} projectId={content.projectId} path={content.path} />;
    case "git":
      return <GitTile key={`${content.section}:${content.projectId}`} tileId={tile.id} section={content.section} projectId={content.projectId} selection={content.selection} />;
    case "launcher":
      return <LauncherTile tile={tile} content={content} />;
  }
}
