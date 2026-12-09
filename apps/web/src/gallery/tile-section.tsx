import { Icon } from "../Icon";
import { CommandCenterPanel } from "../ui/cards/command-center-panel";
import { GoblinMeta } from "../ui/goblin-meta";
import { IconButton } from "../ui/icon-button";
import { Launcher } from "../ui/launcher";
import { Tile } from "../ui/tile";
import { Composer } from "../ui/composer";
import { ComposerFixture } from "./composer-fixture";
import { CrewTileFixture } from "./crew-tile-fixture";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

export function TileSection() {
  return (
    <GallerySection id="tiles" title="Tiles">
      <GalleryGroup title="Title line, action and footer">
        <div className="flex flex-wrap items-start gap-6">
          <div className="h-scene w-composer max-w-full overflow-hidden rounded-surface ring-1 ring-divider">
            <Tile
              lead={<Icon name="terminal" />}
              name="Terminal"
              detail={<GoblinMeta goblinName="Pip" repository="atlas" harness="codex" />}
              action={<IconButton icon="refresh" label="Reload" onClick={noop} />}
              onNewTile={noop}
              onClose={noop}
              footer={
                <div className="px-4 pb-4">
                  <ComposerFixture variant="dock" initialMode="ask" placeholder="Message Pip" />
                </div>
              }
            >
              <pre className="px-4 pb-4 font-mono text-xs leading-relaxed whitespace-pre-wrap">
                <span className="text-muted">atlas $</span> cargo test login{"\n"}
                <span className="text-working">test result: ok. 14 passed; 0 failed</span>
              </pre>
            </Tile>
          </div>
        </div>
      </GalleryGroup>

      <GalleryGroup title="A tile another tile is dragged over by its title: dropping swaps their places">
        <div className="flex flex-wrap items-start gap-6">
          <div className="w-composer max-w-full overflow-hidden rounded-surface ring-1 ring-divider">
            <Tile lead={<Icon name="inbox" />} name="Command Center" isDropTarget onNewTile={noop} onClose={noop}>
              <CommandCenterPanel isWaiting={false}>
                <p className="text-muted">Nothing needs you</p>
              </CommandCenterPanel>
            </Tile>
          </div>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Crew tile: four goblins, running and waiting">
        <div className="w-composer max-w-full overflow-hidden rounded-surface ring-1 ring-divider">
          <CrewTileFixture count={4} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Crew tile: twenty goblins, running and waiting, in a tile that scrolls">
        <div className="h-scene w-composer max-w-full overflow-hidden rounded-surface ring-1 ring-divider">
          <CrewTileFixture count={20} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Crew tile: forty goblins in a wide tile">
        <div className="h-scene-tall max-w-full overflow-hidden rounded-surface ring-1 ring-divider">
          <CrewTileFixture count={40} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Crew tile at phone width: two a row">
        <div className="h-scene w-phone max-w-full overflow-hidden rounded-surface ring-1 ring-divider">
          <CrewTileFixture count={20} isPhone />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Nothing waiting, tools not available yet, and a field with nothing to send">
        <div className="flex flex-wrap items-start gap-6">
          <div className="w-composer max-w-full overflow-hidden rounded-surface ring-1 ring-divider">
            <Tile lead={<Icon name="inbox" />} name="Command Center" onNewTile={noop} onClose={noop} footer={
                <div className="px-4 pb-4">
                  <Composer variant="dock" mode="ask" draft="" placeholder="Message Pip" canSend={false} onDraftChange={noop} onModeChange={noop} onSend={noop} />
                </div>
              }>
              <CommandCenterPanel isWaiting={false}>
                <p className="text-muted">Nothing needs you</p>
              </CommandCenterPanel>
            </Tile>
          </div>
          <div className="w-composer max-w-full overflow-hidden rounded-surface ring-1 ring-divider">
            <Tile lead={<Icon name="plus" />} name="New tile" onClose={noop}>
              <Launcher query="" recents={<p className="px-2 text-muted">No goblins at work</p>} unavailableTools={["terminal", "browser", "files", "git"]} onQueryChange={noop} onOpenTool={noop} />
            </Tile>
          </div>
        </div>
      </GalleryGroup>
    </GallerySection>
  );
}
