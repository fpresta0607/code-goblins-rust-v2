import { useEffect, useMemo, useRef, useState } from "react";
import { Icon, type IconName } from "../Icon";
import { createSettingsClient } from "../settings-api";
import { CrewRow } from "../ui/crew-row";
import { IconButton } from "../ui/icon-button";
import { Launcher, type LauncherToolId } from "../ui/launcher";
import { ResultRow } from "../ui/result-row";
import { readSettingsSection, settingsSection } from "../ui/settings-sections";
import { StateLine } from "../ui/state-line";
import { useLoadable } from "../ui/use-loadable";
import { CrewDetail } from "./crew-detail";
import { crewLabel, memberForChat, type CrewMember } from "./crew-model";
import { baseName, fileIcon, folderOf } from "./files-model";
import { PREFERENCES } from "./preferences";
import { fileResults, isFileSearch, launcherResults, type LauncherTool } from "./launcher-search";
import { projectChoices } from "./project-choices";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";
import type { Tile, TileContent } from "./tile-layout";

const TOOL_RESULTS: Readonly<Record<LauncherTool, { icon: IconName; title: string; detail: string; content: TileContent }>> = {
  usage: { icon: "gauge", title: "Usage", detail: "This month, context", content: { kind: "usage", chatId: null } },
  help: { icon: "spark", title: "Help", detail: "Ways to start, keys", content: { kind: "help" } },
  quests: { icon: "task", title: "Quests", detail: "Stages, checks, rules", content: { kind: "quests", questId: null } },
  files: { icon: "folder", title: "Files", detail: "Folders, pictures", content: { kind: "files", projectId: null, path: null } },
  git: { icon: "repo", title: "Git", detail: "Pull requests, issues", content: { kind: "git", section: "pull-requests", projectId: null, selection: null } },
};

type LauncherTileProps = {
  tile: Tile;
  content: Extract<TileContent, { kind: "launcher" }>;
};

/** The empty tile: one search field, the tools, and goblins from active work. It becomes what is chosen in it. */
export function LauncherTile({ tile, content }: LauncherTileProps) {
  const { token, chats, crew, crewSources, projects, tiles, away } = useShell();
  const settings = useMemo(() => createSettingsClient(token), [token]);
  const [query, setQuery] = useState("");
  const ownProjects = projectChoices(projects, crewSources.tasks).projects;
  const fileLists = useLoadable(
    isFileSearch(query)
      ? (signal) => Promise.all(ownProjects.map(async (project) => ({ projectId: project.id, projectName: project.title, paths: (await settings.projectFileList(project.id, signal)).paths })))
      : null,
    ownProjects.map((project) => project.id).join(),
  );
  const files = isFileSearch(query) && fileLists.state.status === "ready" ? fileResults(query, fileLists.state.data) : [];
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
  const results = launcherResults(query, crew, everyone, files, away.hasLatestReport);

  const openTool = (toolId: LauncherToolId) => {
    if (toolId === "goblin") tiles.choose(tile.id, { kind: "crew" });
    if (toolId === "command-center") tiles.choose(tile.id, { kind: "command-center" });
    if (toolId === "usage") tiles.choose(tile.id, TOOL_RESULTS.usage.content);
    if (toolId === "quests") tiles.choose(tile.id, TOOL_RESULTS.quests.content);
    if (toolId === "terminal") tiles.choose(tile.id, { kind: "terminal", sessionId: null });
    if (toolId === "connections") tiles.choose(tile.id, { kind: "connections", connectorId: null });
    if (toolId === "browser") tiles.choose(tile.id, { kind: "browser", projectId: null });
    if (toolId === "files") tiles.choose(tile.id, TOOL_RESULTS.files.content);
    if (toolId === "git") tiles.choose(tile.id, TOOL_RESULTS.git.content);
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
          onQueryChange={setQuery}
          onOpenTool={openTool}
          recents={
            <>
              {results.length === 0 && <StatusLine text={query.trim() ? "Nothing matches" : "No goblins at work"} className="px-2" />}
              {results.map((result) => {
                if (result.kind === "file") {
                  const { file } = result;
                  return (
                    <ResultRow
                      key={`${file.projectId}:${file.path}`}
                      icon={fileIcon(file.path)}
                      title={baseName(file.path)}
                      detail={
                        <>
                          <span>{file.projectName}</span>
                          {folderOf(file.path) && <span className="wrap-anywhere">{folderOf(file.path)}</span>}
                        </>
                      }
                      onClick={() => tiles.choose(tile.id, { kind: "files", projectId: file.projectId, path: file.path })}
                    />
                  );
                }
                if (result.kind === "away-report") {
                  return (
                    <ResultRow
                      key={result.kind}
                      icon="moon"
                      title="Away report"
                      detail="The last return"
                      onClick={away.openLatestReport}
                    />
                  );
                }
                if (result.kind === "settings") {
                  const { section } = result;
                  return (
                    <ResultRow
                      key={result.kind}
                      icon="settings"
                      title="Settings"
                      detail={section ? settingsSection(section).label : "Agents, keys, theme"}
                      onClick={() => tiles.choose(tile.id, { kind: "settings", section: section ?? readSettingsSection(PREFERENCES) })}
                    />
                  );
                }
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
              {isFileSearch(query) && fileLists.state.status === "error" && <StateLine kind="error" text={fileLists.state.message} onRetry={fileLists.reload} />}
            </>
          }
        />
      </div>
    </TileFrame>
  );
}
