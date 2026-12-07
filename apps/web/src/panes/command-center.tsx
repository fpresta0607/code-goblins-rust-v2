import { GoblinPortrait } from "../GoblinArt";
import { Icon } from "../Icon";
import { useRemote, useWorkspace } from "../workspace-state";
import { ErrorText, IconButton, Status, Toolbar } from "./shared";

/** Read-only attention index over authoritative existing endpoints. Decisions stay
 * with the scoped approval/task controls. This is not yet a durable CEO inbox. */
export function CommandCenterPane() {
  const { api, projects, connected, openProject } = useWorkspace();
  const tasks = useRemote("attention:tasks", (signal) => api.tasks(signal), 2500);
  const approvals = useRemote("attention:approvals", (signal) => api.approvals(signal), 2500);
  const attention = (tasks.value || []).filter((task) => ["ready", "uncertain", "needs_attention"].includes(task.state)).sort((a, b) => Number(a.state === "ready") - Number(b.state === "ready") || a.updated_at_ms - b.updated_at_ms || a.id.localeCompare(b.id));
  const pending = (approvals.value || []).filter((approval) => approval.state === "awaiting_approval").sort((a, b) => a.created_at_ms - b.created_at_ms || a.operation_id.localeCompare(b.operation_id));
  const name = (id: string) => projects.find((project) => project.id === id)?.name || id;
  const registered = (id: string) => projects.some((project) => project.id === id);
  const stale = !connected || !!tasks.error || !!approvals.error;
  return (
    <section className="pane attention-pane" aria-label="Command Center">
      <Toolbar><strong>Command Center</strong><span className="toolbar-spacer" /><IconButton icon="refresh" title="Refresh attention" onClick={() => { tasks.refresh(); approvals.refresh(); }} /></Toolbar>
      <div className="scroll-pane attention-content">
        <header className="attention-heading"><GoblinPortrait role="ceo" motion={!stale && (pending.length || attention.length) ? "attention" : undefined} /><div><h2>Overlord, your crew awaits.</h2><p>Task results and tool requests across projects.</p></div></header>
        {stale && <p role="status" className="callout">Attention feed unavailable or stale. Reconnect before taking action.</p>}
        <ErrorText>{tasks.error || approvals.error}</ErrorText>
        {pending.map((approval) => (
          <article className="attention-card" key={`mcp:${approval.operation_id}`}>
            <header><GoblinPortrait role="planner" motion={stale ? undefined : "attention"} /><div><small>{name(approval.project_id)}</small><h3>{approval.tool}</h3></div><Status value={approval.state} /></header>
            <p>Tool authorization requested by {approval.server_id}.</p>
            <details><summary>Request arguments</summary><pre>{JSON.stringify(approval.arguments, null, 2)}</pre></details>
            <button disabled={stale || !registered(approval.project_id)} onClick={() => openProject(approval.project_id, "connections", approval.operation_id)}><Icon name="plug" /> Inspect tool request</button>
          </article>
        ))}
        {attention.map((task) => (
          <article className="attention-card" key={`task:${task.id}`}>
            <header><GoblinPortrait role={task.state === "ready" ? "finisher" : "builder"} motion={stale ? undefined : task.state === "ready" ? "celebrate" : "attention"} /><div><small>{name(task.project_id)}</small><h3>{task.title}</h3></div><Status value={task.state} /></header>
            <p>{task.state === "ready" ? "Ready for inspection. Shipping remains explicit." : task.last_error || "Inspect the task's latest state."}</p>
            <button disabled={stale || !registered(task.project_id)} onClick={() => openProject(task.project_id, "tasks", task.id)}><Icon name="task" /> Inspect task</button>
          </article>
        ))}
        {tasks.loading || approvals.loading ? <p role="status" className="muted">Loading attention…</p> : !stale && !pending.length && !attention.length ? <p role="status" className="muted">No task results or tool approvals awaiting attention.</p> : null}
      </div>
    </section>
  );
}
