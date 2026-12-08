import { useState } from "react";
import { Icon } from "../Icon";
import { CommandCenterPanel } from "../ui/cards/command-center-panel";
import { GoblinMeta } from "../ui/goblin-meta";
import { IconButton } from "../ui/icon-button";
import { Launcher } from "../ui/launcher";
import { Tile } from "../ui/tile";
import { TileInput } from "../ui/tile-input";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

export function TileSection() {
  const [draft, setDraft] = useState("");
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
              footer={<TileInput draft={draft} placeholder="Message Pip" onDraftChange={setDraft} onAttach={noop} onPause={noop} onSend={noop} />}
            >
              <pre className="px-4 pb-4 font-mono text-xs leading-relaxed whitespace-pre-wrap">
                <span className="text-muted">atlas $</span> cargo test login{"\n"}
                <span className="text-working">test result: ok. 14 passed; 0 failed</span>
              </pre>
            </Tile>
          </div>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Nothing waiting, tools not available yet, and a field with no attach or pause">
        <div className="flex flex-wrap items-start gap-6">
          <div className="w-composer max-w-full overflow-hidden rounded-surface ring-1 ring-divider">
            <Tile lead={<Icon name="inbox" />} name="Command Center" onNewTile={noop} onClose={noop} footer={<TileInput draft="" placeholder="Message Pip" canSend={false} onDraftChange={noop} onSend={noop} />}>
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
