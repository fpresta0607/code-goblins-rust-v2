import { useState } from "react";
import { CrewSessionRow } from "../ArcadeUI";
import { GoblinWelcome } from "../GoblinArt";
import { Icon } from "../Icon";
import { projectForChat, roleForChat, sessionActivity } from "../session-identity";
import { useWorkspace } from "../workspace-state";

export function CrewPane() {
  const { chats, projects, ceoBinding, taskRecords, crewFresh, connected, openProject } = useWorkspace();
  const [search, setSearch] = useState("");
  const [activeOnly, setActiveOnly] = useState(false);
  const fresh = connected && crewFresh;
  const rows = chats.map(chat => ({
    chat, project: projectForChat(chat, projects), role: roleForChat(chat.id, ceoBinding, taskRecords),
  })).filter(({chat,project,role}) => {
    const state = sessionActivity(chat, fresh);
    return (!activeOnly || ["Working","Terminal active","Queued","Stopping","Needs inspection","Messages queued"].includes(state)) &&
      [chat.title || chat.id, project?.name || "", role, chat.kind].join(" ").toLowerCase().includes(search.trim().toLowerCase());
  }).sort((a,b) => Number(b.role === "ceo") - Number(a.role === "ceo") ||
    b.chat.updated_at_ms - a.chat.updated_at_ms || a.chat.id.localeCompare(b.chat.id));
  return <section className="pane scroll-pane crew-pane" aria-label="Live crew">
    <header className="crew-heading"><GoblinWelcome /><div><span className="crew-chapter">Workshop roster</span><h2>Your crew</h2><p>Choose a Goblin to open its conversation.</p></div></header>
    <div className="crew-controls">
      <label className="tile-picker-search"><Icon name="search" /><input aria-label="Search crew" placeholder="Find a Goblin…" value={search} onChange={event => setSearch(event.target.value)} /></label>
      <label className="crew-filter"><input type="checkbox" checked={activeOnly} disabled={!fresh} onChange={event => setActiveOnly(event.target.checked)} /> Active only</label>
    </div>
    {!fresh && <p role="status" className="muted small">Current crew state unavailable. Last known sessions are shown.</p>}
    <div className="crew-list">
      {rows.map(({chat,project,role}) => <CrewSessionRow key={chat.id} chat={chat} role={role} fresh={fresh} project={project?.name || "Scope unavailable"}
        disabled={!project || !connected} onOpen={() => { if (project) openProject(project.id, "chat", chat.id); }} />)}
    </div>
    {!rows.length && <p className="muted small">{fresh ? "No matching conversations." : "Waiting for the controller."}</p>}
  </section>;
}
