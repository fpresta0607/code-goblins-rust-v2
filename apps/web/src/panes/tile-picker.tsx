import { useState } from "react";
import { GoblinWelcome } from "../GoblinArt";
import { Icon } from "../Icon";
import { PANE_KINDS, PANE_META, type ToolKind } from "../workspace-layout";

const detail: Record<ToolKind, { label: string; description: string }> = {
  ceo: { label: "CEO", description: "Open your portfolio conversation and project work" },
  chat: { label: "Goblin chat", description: "Start or reopen a coding conversation" },
  terminal: { label: "Terminal / shell", description: "Create or attach a persistent terminal" },
  browser: { label: "Browser", description: "Connected preview and browser tools" },
  board: { label: "Board", description: "Development graphs and active work" },
  tasks: { label: "Tasks", description: "Create and inspect development tasks" },
  "command-center": { label: "Command Center", description: "Attention across registered projects" },
  resources: { label: "Resource diagnostics", description: "CPU, RAM, disk and queue health" },
  connections: { label: "MCP & connections", description: "Harnesses, tools, credentials and permissions" },
  context: { label: "Context", description: "Search shared project knowledge" },
  files: { label: "Files", description: "Browse and read project files" },
  review: { label: "Review", description: "Annotate project screenshots and save visual feedback" },
  changes: { label: "Git / changes", description: "Inspect diffs and delivery operations" },
  verification: { label: "Verification", description: "Run checks and inspect evidence" },
};

export function TilePicker({ select }: { select: (kind: ToolKind) => void }) {
  const [query, setQuery] = useState("");
  const search = query.trim().toLowerCase();
  const choices = PANE_KINDS.filter((kind) =>
    [kind, detail[kind].label, detail[kind].description].some((text) => text.toLowerCase().includes(search)),
  );
  return (
    <section className="pane tile-picker" aria-label="Choose a workspace tile">
      <div className="tile-picker-content">
        <header className="tile-picker-heading">
          <GoblinWelcome />
          <div><h2>Choose your tool</h2><p>Make this space your own.</p></div>
        </header>
        <label className="tile-picker-search">
          <Icon name="search" />
          <input aria-label="Search workspace tools" value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Find a tool…" />
        </label>
        <div className="tile-picker-grid">
          {choices.map((kind) => (
            <button key={kind} type="button" className="tile-choice" aria-label={PANE_META[kind].title} onClick={() => select(kind)}>
              <Icon name={PANE_META[kind].icon} />
              <span><strong>{detail[kind].label}</strong><small>{detail[kind].description}</small></span>
            </button>
          ))}
        </div>
        {!choices.length && <p role="status" className="muted">No matching tools.</p>}
        <p className="tile-picker-hint">Choose a tool to fill this tile. Closing a tile keeps running work alive.</p>
      </div>
    </section>
  );
}
