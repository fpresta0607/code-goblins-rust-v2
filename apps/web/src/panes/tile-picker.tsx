import { useState } from "react";
import { PixelCharacter } from "../design-system/pixel-character";
import { LauncherChoice, type WorkshopTone } from "../design-system/primitives";
import { CrewSessionRow } from "../ArcadeUI";
import { Icon } from "../Icon";
import { projectForChat, roleForChat } from "../session-identity";
import { useWorkspace } from "../workspace-state";
import { PANE_KINDS, PANE_META, type ToolKind } from "../workspace-layout";

const detail: Record<ToolKind, { label: string; keywords: string; tone: WorkshopTone }> = {
  ceo: { label: "CEO", keywords: "portfolio coordinator", tone: "gold" },
  chat: { label: "Chat", keywords: "new conversation coding agent", tone: "jade" },
  crew: { label: "Live crew", keywords: "agent sessions workers monitoring", tone: "lavender" },
  terminal: { label: "Terminal", keywords: "shell console", tone: "sky" },
  browser: { label: "Browser", keywords: "preview web", tone: "sky" },
  board: { label: "Board", keywords: "development graph work", tone: "lavender" },
  tasks: { label: "Tasks", keywords: "jobs development", tone: "gold" },
  "command-center": { label: "Decisions", keywords: "command center approval attention", tone: "gold" },
  resources: { label: "Resources", keywords: "diagnostics cpu ram disk queue", tone: "sky" },
  connections: { label: "Connections", keywords: "mcp harness credentials tools", tone: "lavender" },
  "quick-connect": { label: "Quick Connect", keywords: "ssh host worker remote connection", tone: "sky" },
  context: { label: "Context", keywords: "knowledge search", tone: "jade" },
  files: { label: "Files", keywords: "repository editor", tone: "jade" },
  review: { label: "Review", keywords: "screenshots visual feedback", tone: "lavender" },
  changes: { label: "Changes", keywords: "git diff delivery", tone: "sky" },
  verification: { label: "Verification", keywords: "tests checks evidence", tone: "gold" },
};
const order: ToolKind[] = ["chat","crew","terminal","browser","files","changes","board","tasks","ceo","command-center","connections","quick-connect","context","resources","review","verification"];

export function TilePicker({ projectId, select }: { projectId: string; select: (kind: ToolKind, reference?: string, title?: string) => void }) {
  const [query, setQuery] = useState("");
  const { chats, projects, ceoBinding, taskRecords, crewFresh, connected } = useWorkspace();
  const search = query.trim().toLowerCase();
  const choices = order.filter(kind => PANE_KINDS.includes(kind) &&
    [kind, detail[kind].label, detail[kind].keywords].some(text => text.toLowerCase().includes(search)));
  const suggestions = chats.filter(chat => projectForChat(chat, projects)?.id === projectId &&
    [chat.title || chat.id, chat.kind, roleForChat(chat.id, ceoBinding, taskRecords)].join(" ").toLowerCase().includes(search))
    .sort((a,b) => b.updated_at_ms-a.updated_at_ms || a.id.localeCompare(b.id)).slice(0, search ? 8 : 3);
  return <section className="pane tile-picker arcade-launcher" aria-label="Choose a workspace tile">
    <div className="tile-picker-content">
      <header className="tile-picker-heading"><PixelCharacter /><h2>What are we exploring?</h2></header>
      <label className="tile-picker-search"><Icon name="search" />
        <input aria-label="Search workspace tools" value={query} onChange={event => setQuery(event.target.value)} placeholder="Find a tool or conversation…" />
      </label>
      <div className="tile-picker-grid">
        {choices.map(kind => <LauncherChoice key={kind} className="tile-choice" tone={detail[kind].tone} glyph={<Icon name={PANE_META[kind].icon} />}
          aria-label={PANE_META[kind].title} title={detail[kind].keywords} onClick={() => select(kind)}>
          {detail[kind].label}
        </LauncherChoice>)}
      </div>
      {!!suggestions.length && <section className="launcher-suggestions" aria-label="Recent conversations">
        <h3>{search ? "Matching conversations" : "Continue working"}</h3>
        {suggestions.map(chat => <CrewSessionRow key={chat.id} chat={chat} role={roleForChat(chat.id,ceoBinding,taskRecords)}
          project={projects.find(project => project.id === projectId)?.name || ""} fresh={connected && crewFresh}
          disabled={!connected} onOpen={() => select("chat", chat.id, chat.title || "Chat")} />)}
      </section>}
      {!choices.length && !suggestions.length && <p role="status" className="muted">No matching tools or conversations.</p>}
    </div>
  </section>;
}
