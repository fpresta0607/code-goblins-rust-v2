import { useEffect, useMemo, useRef, useState } from "react";
import { Icon } from "../Icon";
import { CrewRow } from "../ui/crew-row";
import { IconButton } from "../ui/icon-button";
import { Launcher, type LauncherToolId } from "../ui/launcher";
import { ResultRow } from "../ui/result-row";
import { CrewDetail } from "./crew-detail";
import { memberForChat, type CrewMember } from "./crew-model";
import { launcherResults } from "./launcher-search";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";
import type { Tile, TileContent } from "./tile-layout";

// Tools that still live in the classic workspace.
const UNAVAILABLE_TOOLS: readonly LauncherToolId[] = ["terminal", "browser", "files", "git", "quests", "connections", "usage"];

type LauncherTileProps = {
  tile: Tile;
  content: Extract<TileContent, { kind: "launcher" }>;
};

/** The empty tile: one search field, the tools, and goblins from active work. It becomes what is chosen in it. */
export function LauncherTile({ tile, content }: LauncherTileProps) {
  const { chats, crew, crewSources, tiles } = useShell();
  const [query, setQuery] = useState("");
  const [isListingAll, setIsListingAll] = useState(false);
  const frameRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    frameRef.current?.querySelector("input")?.focus();
  }, []);

  const everyone = useMemo(() => {
    const members = new Map<string, CrewMember>();
    for (const chat of chats) {
      if (chat.id === crewSources.ceo?.chat_id) continue;
      const member = memberForChat(chat.id, crewSources);
      if (member) members.set(member.id, member);
    }
    return [...members.values()];
  }, [chats, crewSources]);
  const results = launcherResults(query, crew, everyone, isListingAll);

  const openTool = (toolId: LauncherToolId) => {
    if (toolId === "goblin") setIsListingAll(true);
    if (toolId === "command-center") tiles.choose(tile.id, { kind: "command-center" });
  };
  const isBelow = content.placement === "down";

  return (
    <TileFrame
      tileId={tile.id}
      lead={<Icon name="plus" />}
      name="New tile"
      hasNewTile={false}
      action={
        <IconButton
          icon={isBelow ? "next" : "arrow-down"}
          label={isBelow ? "Place right" : "Place below"}
          onClick={() => tiles.placeLauncher(tile, content.anchorId, isBelow ? "right" : "down")}
        />
      }
    >
      <div ref={frameRef}>
        <Launcher
          query={query}
          unavailableTools={UNAVAILABLE_TOOLS}
          onQueryChange={setQuery}
          onOpenTool={openTool}
          recents={
            <>
              {results.length === 0 && <StatusLine text={query.trim() ? "Nothing matches" : "No goblins at work"} className="px-2" />}
              {results.map((result) =>
                result.kind === "settings" ? (
                  <ResultRow key="settings" icon="settings" title="Settings" detail="Theme, classic workspace" onClick={() => tiles.choose(tile.id, { kind: "settings" })} />
                ) : (
                  <CrewRow
                    key={result.member.id}
                    persona={result.member.persona}
                    state={result.member.state}
                    title={result.member.title}
                    detail={<CrewDetail member={result.member} />}
                    onSelect={() => tiles.choose(tile.id, { kind: "goblin", chatId: result.member.chatId })}
                  />
                ),
              )}
            </>
          }
        />
      </div>
    </TileFrame>
  );
}
