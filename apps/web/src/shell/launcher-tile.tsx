import { useEffect, useMemo, useRef, useState } from "react";
import { Icon, type IconName } from "../Icon";
import { CrewRow } from "../ui/crew-row";
import { IconButton } from "../ui/icon-button";
import { Launcher, type LauncherToolId } from "../ui/launcher";
import { ResultRow } from "../ui/result-row";
import { CrewDetail } from "./crew-detail";
import { crewLabel, memberForChat, type CrewMember } from "./crew-model";
import { launcherResults, type LauncherTool } from "./launcher-search";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";
import type { Tile, TileContent } from "./tile-layout";

// Tools that still live in the classic workspace.
export const UNAVAILABLE_TOOLS = ["browser", "files", "git"] as const satisfies readonly LauncherToolId[];

const TOOL_RESULTS: Readonly<Record<LauncherTool, { icon: IconName; title: string; detail: string; content: TileContent }>> = {
  settings: { icon: "settings", title: "Settings", detail: "Agents, keys, theme", content: { kind: "settings" } },
  usage: { icon: "gauge", title: "Usage", detail: "This month, context", content: { kind: "usage", chatId: null } },
  help: { icon: "spark", title: "Help", detail: "Ways to start, keys", content: { kind: "help" } },
  quests: { icon: "task", title: "Quests", detail: "Stages, checks, rules", content: { kind: "quests", questId: null } },
};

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
    if (toolId === "usage") tiles.choose(tile.id, TOOL_RESULTS.usage.content);
    if (toolId === "quests") tiles.choose(tile.id, TOOL_RESULTS.quests.content);
    if (toolId === "terminal") tiles.choose(tile.id, { kind: "terminal", sessionId: null });
    if (toolId === "connections") tiles.choose(tile.id, { kind: "connections", connectorId: null });
  };
  const isBelow = content.placement === "down";

  return (
    <TileFrame
      tileId={tile.id}
      data-feature="launcher"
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
              {results.map((result) => {
                if (result.kind !== "goblin") {
                  const tool = TOOL_RESULTS[result.kind];
                  return <ResultRow key={result.kind} icon={tool.icon} title={tool.title} detail={tool.detail} onClick={() => tiles.choose(tile.id, tool.content)} />;
                }
                return (
                  <CrewRow
                    key={result.member.id}
                    persona={result.member.persona}
                    state={result.member.state}
                    title={result.member.title}
                    label={crewLabel(result.member)}
                    detail={<CrewDetail member={result.member} />}
                    onSelect={() => tiles.choose(tile.id, { kind: "goblin", chatId: result.member.chatId })}
                  />
                );
              })}
            </>
          }
        />
      </div>
    </TileFrame>
  );
}
