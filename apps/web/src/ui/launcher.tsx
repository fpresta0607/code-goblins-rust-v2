import type { ReactNode } from "react";
import { Icon, type IconName } from "../Icon";
import { Goblin } from "./goblin";

export type LauncherToolId = "goblin" | "terminal" | "browser" | "files" | "git" | "quests" | "command-center" | "connections" | "usage";

const LAUNCHER_TOOLS: readonly { id: LauncherToolId; label: string; icon?: IconName }[] = [
  { id: "goblin", label: "Goblin" },
  { id: "terminal", label: "Terminal", icon: "terminal" },
  { id: "browser", label: "Browser", icon: "globe" },
  { id: "files", label: "Files", icon: "folder" },
  { id: "git", label: "Git", icon: "repo" },
  { id: "quests", label: "Quests", icon: "task" },
  { id: "command-center", label: "Command Center", icon: "inbox" },
  { id: "connections", label: "Connections", icon: "plug" },
  { id: "usage", label: "Usage", icon: "gauge" },
];

type LauncherProps = {
  query: string;
  recents: ReactNode;
  unavailableTools?: readonly LauncherToolId[];
  onQueryChange: (query: string) => void;
  onOpenTool: (id: LauncherToolId) => void;
};

export function Launcher({ query, recents, unavailableTools = [], onQueryChange, onOpenTool }: LauncherProps) {
  return (
    <div className="grid grid-cols-1 content-start justify-items-center gap-6 px-6 py-8">
      <div className="grid w-launcher max-w-full grid-cols-1 gap-6">
        <h3 className="text-center font-display text-lg leading-tight">Open what?</h3>
        <div className="field-frame flex items-center gap-3 rounded-surface border-2 border-edge px-4 py-3 text-md text-muted">
          <Icon name="search" />
          <input
            aria-label="Search"
            placeholder="Search goblins, files, quests, settings"
            value={query}
            onChange={(event) => onQueryChange(event.target.value)}
            className="min-w-0 flex-1 text-text placeholder:text-muted"
          />
        </div>
        <div className="grid grid-cols-3 gap-2">
          {LAUNCHER_TOOLS.map((tool) => (
            <button
              key={tool.id}
              type="button"
              disabled={unavailableTools.includes(tool.id)}
              onClick={() => onOpenTool(tool.id)}
              className="grid content-start justify-normal justify-items-center gap-2 rounded-surface bg-tint px-2 py-4 transition-colors hover:bg-divider disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none"
            >
              {tool.icon ? <Icon name={tool.icon} className="size-6" /> : <Goblin persona="general" state="idle" size="sm" />}
              {tool.label}
            </button>
          ))}
        </div>
        <div className="grid gap-1">
          <span className="px-2 text-xs text-muted">From your work</span>
          {recents}
        </div>
      </div>
    </div>
  );
}
