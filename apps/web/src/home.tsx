import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ApiError, bytes, createClient, statusLabel, type Client, type Overview, type Session, type StartRequest, type TerminalRead, type Workflow } from "./client";
import { Icon } from "./Icon";
import { HomePanels, type HomePanel } from "./home-panels";
import { HomePanelRow, MAX_HOME_VIEWS, type AddableTile, type HomeTile } from "./home-panel-row";
import { PanelRow } from "./panel-row";

const LAYOUT_KEY = "goblins-home-views-v1";
const newId = () => `session-${crypto.randomUUID().slice(0, 8)}`;
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);
const stopped = new Set(["finished", "cancelled"]);
function savedViews(): HomeTile[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(LAYOUT_KEY) || "null");
    if (Array.isArray(value)) return [...new Set(value.filter((v): v is HomeTile => typeof v === "string" && (v === "Resources" || v === "Queue" || v === "Workflows" || v.startsWith("session:"))))].slice(0, MAX_HOME_VIEWS);
  } catch { /* Use the useful default views. */ }
  return ["Resources", "Queue"];
}

export function Home() {
  const token = document.querySelector<HTMLMetaElement>('meta[name="goblins-instance"]')?.content || "";
  const client = useMemo(() => createClient(token), [token]);
  const [sessions, setSessions] = useState<Session[]>([]);
  const [workflows, setWorkflows] = useState<Workflow[]>([]);
  const [overview, setOverview] = useState<Overview | null>(null);
  const [connected, setConnected] = useState(false);
  const [connection, setConnection] = useState(token ? "Connecting" : "Controller not connected");
  const [error, setError] = useState("");
  const [updated, setUpdated] = useState(0);
  const [views, setViews] = useState<HomeTile[]>(savedViews);
  const [full, setFull] = useState("");
  const grid = useRef<HTMLElement>(null);
  const [resizing, setResizing] = useState(false);
  const [reload, setReload] = useState(0);
  const refresh = useCallback(() => setReload((n) => n + 1), []);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<Record<string, boolean>>({});
  const operations = useRef(new Map<string, { key: string; id: string }>());
  const [notice, setNotice] = useState("");

  useEffect(() => {
    if (!token) return;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      try {
        const [nextSessions, nextResources, nextWorkflows] = await Promise.all([client.sessions(controller.signal), client.resources(controller.signal), client.workflows(controller.signal)]);
        if (controller.signal.aborted) return;
        setSessions(nextSessions); setOverview(nextResources); setWorkflows(nextWorkflows); setUpdated(Date.now());
        setConnected(true); setConnection("Connected"); setError("");
      } catch (error) {
        if (controller.signal.aborted) return;
        setConnected(false);
        setConnection(error instanceof ApiError && error.status === 403 ? "Reload to reconnect" : "Disconnected");
        setError(errorText(error));
      } finally {
        if (!controller.signal.aborted) timer = setTimeout(() => void poll(), 2500);
      }
    };
    void poll();
    return () => { controller.abort(); clearTimeout(timer); };
  }, [client, token, reload]);

  const toggle = useCallback((tile: HomeTile) => {
    if (!views.includes(tile) && views.length >= MAX_HOME_VIEWS) {
      setNotice(`You have ${MAX_HOME_VIEWS} views open. Close a view to add another; its session keeps running.`);
      return;
    }
    setViews((current) => {
      const next = current.includes(tile) ? current.filter((v) => v !== tile) : [...current, tile];
      try { localStorage.setItem(LAYOUT_KEY, JSON.stringify(next)); } catch { /* Layout remains in memory. */ }
      return next;
    });
    setFull("");
  }, [views]);
  useEffect(() => {
    const key = (event: KeyboardEvent) => { if (event.key === "Escape") setFull(""); };
    window.addEventListener("keydown", key); return () => window.removeEventListener("keydown", key);
  }, []);

  const act = async (session: Session, action: "send" | "interrupt" | "kill", text?: string) => {
    if (!connected || busy[session.id]) return;
    if (action === "kill" && !window.confirm(session.launch_state === "queued" ? `Remove ${session.id} from the queue?` : `End ${session.id}? Its working files will remain.`)) return;
    const key = JSON.stringify({ action, text });
    const previous = operations.current.get(session.id);
    const operation = previous?.key === key ? previous.id : crypto.randomUUID();
    operations.current.set(session.id, { key, id: operation });
    setBusy((old) => ({ ...old, [session.id]: true })); setNotice("");
    try {
      await client.action(session.id, action, operation, text);
      operations.current.delete(session.id);
      if (action === "send") setDrafts((old) => ({ ...old, [session.id]: "" }));
      setNotice(action === "send" ? "Text submitted. Refresh the terminal snapshot to see the response." : action === "interrupt" ? "Interrupt acknowledged. Check the session's output before continuing." : "End request acknowledged. The queue shows the current outcome.");
      refresh();
    } catch (error) {
      setNotice(errorText(error));
      // Retain the operation ID. Retrying the same action cannot silently send twice.
    } finally { setBusy((old) => ({ ...old, [session.id]: false })); }
  };

  const acknowledge = async (session: Session, operation: string) => {
    if (!connected || busy[session.id]) return;
    if (!window.confirm("Have you inspected this session? Acknowledging records that you accept this action's unknown outcome. It will not repeat the action, establish whether it applied, or release the session's resource reservation.")) return;
    setBusy((old) => ({ ...old, [session.id]: true }));
    try {
      await client.acknowledge(session.id, operation, "Inspected from Goblins Home; accepted unknown outcome");
      setNotice("Acknowledgment recorded. The original action remains non-replayable."); refresh();
    } catch (error) { setNotice(errorText(error)); }
    finally { setBusy((old) => ({ ...old, [session.id]: false })); }
  };

  const workflowAction = async (workflow: Workflow, action: "cancel" | "approve", node?: string) => {
    const key = `workflow:${workflow.id}`;
    if (!connected || busy[key]) return;
    if (action === "cancel" && !window.confirm(`Cancel ${workflow.title || workflow.id} and its unfinished sessions?`)) return;
    setBusy((old) => ({ ...old, [key]: true }));
    try { await client.workflowAction(workflow.id, action, node); refresh(); }
    catch (error) { setNotice(errorText(error)); }
    finally { setBusy((old) => ({ ...old, [key]: false })); }
  };

  const addable: AddableTile[] = [
    { tile: "Resources", name: "Resources" }, { tile: "Queue", name: "Queue & sessions" }, { tile: "Workflows", name: "Workflows" },
    ...sessions.map((session): AddableTile => ({ tile: `session:${session.id}`, name: session.id })),
  ];
  const panels: HomePanel[] = views.map((tile) => {
    const selected = tile.startsWith("session:") ? sessions.find((s) => s.id === tile.slice(8)) : undefined;
    const label = tile === "Queue" ? "Queue & sessions" : tile === "Resources" ? "Resources" : tile === "Workflows" ? "Workflows" : selected?.id || tile.slice(8);
    const head = <header className="tile-head"><h2>{label}</h2><PanelRow isShared controls={[{ id: "maximize", name: "Maximize", label: full === tile ? `Restore ${label}` : `Maximize ${label}`, icon: full === tile ? "restore" : "maximize", importance: 10, onPress: () => setFull((old) => old === tile ? "" : tile) }]} corner={<button className="icon-button" aria-label={`Close ${label} view`} onClick={() => toggle(tile)}><Icon name="close" /></button>} /></header>;
    const body = tile === "Workflows" ? <Workflows workflows={workflows} connected={connected} busy={busy} onAction={(workflow, action, node) => void workflowAction(workflow, action, node)} onSession={(id) => { const view: HomeTile = `session:${id}`; if (!views.includes(view)) toggle(view); }} /> : tile === "Resources" ? <Resources overview={overview} /> : tile === "Queue" ? <Queue sessions={sessions} onOpen={(id) => { const tile: HomeTile = `session:${id}`; if (!views.includes(tile)) toggle(tile); }} /> : selected ? <SessionView client={client} session={selected} connected={connected} busy={!!busy[selected.id]} draft={drafts[selected.id] || ""} onDraft={(text) => setDrafts((old) => ({ ...old, [selected.id]: text }))} onAction={(action, text) => void act(selected, action, text)} onAcknowledge={(operation) => void acknowledge(selected, operation)} /> : <p className="empty">{connected ? "This session is no longer registered." : "Waiting for the controller…"}</p>;
    return { tile, label, kind: "runtime-tile", head, body };
  });

  return <div className={"app" + (resizing ? " resizing" : "")}>
    <header className="topbar"><a className="brand" href="/" aria-label="Goblins Home"><Icon name="command-center" /><span>Goblins<span className="version">V2</span></span></a><nav aria-label="Workspace"><span className="active">Home</span></nav><div className="connection" role="status"><span className={connected ? "dot live" : "dot"} />{connection}</div><button className="icon-button" aria-label="Refresh connection" onClick={refresh}><Icon name="refresh" /></button></header>
    {!token && <div className="banner">Build Home and open the address printed by <code>goblinsd serve --ui-dist apps/web/dist</code>. This page connects directly to the Rust controller.</div>}
    {error && <div className="banner" role="alert">{error}{connection === "Reload to reconnect" && <button onClick={() => location.reload()}>Reload Home</button>}</div>}
    <div className="workspace-title"><div><p className="eyebrow">YOUR WORKSPACE</p><h1>Make room for the next idea.</h1><p>Persistent sessions, with resources reserved before work starts.</p></div><HomePanelRow open={views.map((tile) => addable.find((a) => a.tile === tile) || { tile, name: tile.slice(8) })} addable={addable} onToggle={toggle} /></div>
    <main className={"workspace" + (full ? " has-full" : "") + (views.length ? " has-tiles" : "")}>
      <section className="start-panel" aria-label="Start a session" hidden={!!full}>
        <div className="section-heading"><Icon name="terminal" /><div><h2>Start a session</h2><p>Choose a project and a command. Goblins handles the queue.</p></div></div>
        <StartForm client={client} connected={connected} overview={overview} onStarted={(session) => { setSessions((old) => [session, ...old.filter((s) => s.id !== session.id)]); refresh(); }} />
        <div className="scope-note"><Icon name="shield" /><p>Programs run in the selected directory. Terminal snapshots are available here; verification and live terminal attachment are not connected yet.</p></div>
      </section>
      {panels.length > 0 && <HomePanels grid={grid} panels={panels} full={full} onResizing={setResizing} />}
    </main>
    {notice && <div className="action-notice" role="status"><span>{notice}</span><button className="icon-button" aria-label="Dismiss message" onClick={() => setNotice("")}><Icon name="close" /></button></div>}
    <footer className="footer"><span>Rust orchestration · Herdr Core sessions</span><span>{updated ? `Last update ${new Date(updated).toLocaleTimeString()}` : "Awaiting live data"}</span></footer>
  </div>;
}

function StartForm({ client, connected, overview, onStarted }: { client: Client; connected: boolean; overview: Overview | null; onStarted: (session: Session) => void }) {
  const [id, setId] = useState(newId);
  const [cwd, setCwd] = useState("");
  const [program, setProgram] = useState("claude");
  const [args, setArgs] = useState("");
  const [memory, setMemory] = useState("2");
  const [cpu, setCpu] = useState("1");
  const [priority, setPriority] = useState("0");
  const [hard, setHard] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState("");
  const [success, setSuccess] = useState("");
  const submit = async () => {
    if (!connected || sending) return;
    setSending(true); setError(""); setSuccess("");
    try {
      if (!cwd.trim().startsWith("/")) throw new Error("Enter an absolute project directory in the execution environment.");
      const request: StartRequest = {
        id: id.trim(), cwd: cwd.trim(), argv: [program.trim(), ...args.split("\n").filter((v) => v.length > 0)],
        resources: { memory_bytes: Math.round(Number(memory) * 1024 ** 3), cpu_slots: Number(cpu), disk_bytes: 256 * 1024 ** 2, max_processes: 512, enforcement: hard ? "required" : "admission_only" },
        priority: Number(priority),
      };
      const session = await client.start(request);
      onStarted(session); setSuccess(`${session.id} is queued. Its queue card explains any wait.`); setId(newId());
    } catch (error) { setError(errorText(error)); }
    finally { setSending(false); }
  };
  return <form onSubmit={(event) => { event.preventDefault(); void submit(); }}>
    <div className="harness-presets" role="group" aria-label="Program presets">{[{ name: "Claude Code", command: "claude" }, { name: "Codex", command: "codex" }, { name: "Pi", command: "pi" }, { name: "Shell", command: "bash" }].map((preset) => <button type="button" key={preset.command} aria-pressed={program === preset.command} disabled={sending} onClick={() => { setProgram(preset.command); setArgs(""); }}>{preset.name}</button>)}</div>
    <p className="small">Uses your locally installed program and its existing login. Presets add no permission overrides.</p>
    <label>Project directory<input autoComplete="off" value={cwd} onChange={(event) => setCwd(event.target.value)} placeholder="/home/you/projects/my-app" required disabled={sending} /></label>
    <div className="form-pair"><label>Session name<input value={id} onChange={(event) => setId(event.target.value)} pattern="[A-Za-z0-9_.-]+" required disabled={sending} /></label><label>Program<input value={program} list="programs" onChange={(event) => setProgram(event.target.value)} required disabled={sending} /><datalist id="programs"><option value="claude" /><option value="codex" /><option value="pi" /><option value="bash" /></datalist></label></div>
    <label>Arguments <span className="optional">optional · one per line</span><textarea value={args} onChange={(event) => setArgs(event.target.value)} placeholder="Each line is passed as one argument; no shell expansion." rows={3} disabled={sending} /></label>
    <details className="resource-options"><summary>Resource reservations</summary><div className="form-three"><label>RAM (GiB)<input type="number" min="0.125" max="4096" step="0.125" value={memory} onChange={(event) => setMemory(event.target.value)} required /></label><label>CPU slots<input type="number" min="1" max="1024" step="1" value={cpu} onChange={(event) => setCpu(event.target.value)} required /></label><label>Priority<input type="number" min="-100" max="100" step="1" value={priority} onChange={(event) => setPriority(event.target.value)} required /></label></div>
      <label className="check-row"><input type="checkbox" checked={hard} disabled={!overview?.enforcement.available} onChange={(event) => setHard(event.target.checked)} />Require hard CPU, memory and process limits</label><p className="small">{overview?.enforcement.available ? "Reservations control admission. Selecting hard limits also requires the supported OS boundary." : overview?.enforcement.reason || "Checking whether hard limits are available…"}</p>
    </details>
    {error && <p className="form-error" role="alert">{error}</p>}{success && <p className="form-success" role="status">{success}</p>}
    <button className="primary" type="submit" disabled={!connected || sending}><Icon name={sending ? "clock" : "plus"} />{sending ? "Queueing…" : "Queue session"}</button>
  </form>;
}

function Resources({ overview }: { overview: Overview | null }) {
  if (!overview) return <p className="empty">Waiting for resource measurements…</p>;
  const { snapshot, budget } = overview;
  const percent = budget.memory_budget_bytes ? Math.min(100, budget.memory_reserved_bytes / budget.memory_budget_bytes * 100) : 0;
  return <div className="resource-body"><div className="metric-main"><span>RAM reserved for jobs</span><strong>{bytes(budget.memory_reserved_bytes)} <small>/ {bytes(budget.memory_budget_bytes)}</small></strong><div className="meter" role="meter" aria-label="Job memory reservation" aria-valuenow={Math.round(percent)} aria-valuemin={0} aria-valuemax={100}><span style={{ width: `${percent}%` }} /></div></div><dl className="metrics"><div><dt>RAM available now</dt><dd>{bytes(snapshot.available_memory_bytes)}</dd></div><div><dt>Kept for the host</dt><dd>{bytes(budget.host_memory_reserve_bytes)}</dd></div><div><dt>CPU slots reserved</dt><dd>{budget.cpu_slots_reserved} / {budget.cpu_slot_budget ?? "Unknown"}</dd></div><div><dt>CPU activity</dt><dd>{snapshot.cpu_usage_percent == null ? "Measuring…" : `${snapshot.cpu_usage_percent.toFixed(0)}%`}</dd></div><div><dt>Runtime disk available</dt><dd>{bytes(snapshot.disk_available_bytes)}</dd></div><div><dt>Active / maximum jobs</dt><dd>{overview.active_jobs} / {overview.policy.max_concurrent_jobs}</dd></div><div><dt>Queued</dt><dd>{overview.queued_jobs}</dd></div></dl><p className="small">Measured inside {snapshot.measurement_scope.replaceAll("_", " ")}. Reservations are estimates, not measured use or hard limits.</p><p className="small">{overview.enforcement.available ? "Hard-limit mechanism available; each session chooses whether to require it." : "Hard limits unavailable in this environment."}</p></div>;
}

function Queue({ sessions, onOpen }: { sessions: Session[]; onOpen: (id: string) => void }) {
  if (!sessions.length) return <div className="empty"><Icon name="kanban" /><h3>Your queue is clear.</h3><p>New sessions appear here with their current status and any reason they are waiting.</p></div>;
  return <div className="queue-list">{sessions.map((session) => <button className="session-card" key={session.id} onClick={() => onOpen(session.id)}><div><strong>{session.id}</strong><span className={`status ${session.launch_state}`}>{statusLabel(session)}</span></div><p>{bytes(session.resources.memory_bytes)} {session.reservation_held ? "reserved" : "requested"} · {session.resources.cpu_slots} CPU slot{session.resources.cpu_slots === 1 ? "" : "s"}</p>{session.queue_reasons.map((reason, index) => <p className="wait-reason" key={`${reason.code}-${index}`}>{reason.message}</p>)}{session.unresolved_operations?.length ? <span className="wait-reason">{session.unresolved_operations.length} action{session.unresolved_operations.length === 1 ? "" : "s"} needs inspection</span> : null}{session.last_error && <p className="wait-reason">{session.last_error}</p>}<span className="small">Verification: {session.verification.replaceAll("_", " ")}</span></button>)}</div>;
}

function SessionView({ client, session, connected, busy, draft, onDraft, onAction, onAcknowledge }: { client: Client; session: Session; connected: boolean; busy: boolean; draft: string; onDraft: (value: string) => void; onAction: (action: "send" | "interrupt" | "kill", text?: string) => void; onAcknowledge: (operation: string) => void }) {
  const [read, setRead] = useState<TerminalRead | null>(null);
  const [error, setError] = useState("");
  const [reload, setReload] = useState(0);
  useEffect(() => {
    if (!connected || !session.address) return;
    const controller = new AbortController();
    void client.read(session.id, controller.signal).then((value) => { setRead(value); setError(""); }).catch((error) => { if (!controller.signal.aborted) setError(errorText(error)); });
    return () => controller.abort();
  }, [client, connected, session.id, session.address, reload]);
  const unresolved = session.unresolved_operations || [];
  const active = session.launch_state === "running" && !!session.address && unresolved.length === 0;
  return <div className="session-view"><div className="session-state"><span className={`status ${session.launch_state}`}>{statusLabel(session)}</span><span>Verification: {session.verification.replaceAll("_", " ")}</span></div>{session.queue_reasons.map((reason, i) => <p className="wait-reason" key={i}>{reason.message}</p>)}{session.last_error && <p className="wait-reason">{session.last_error}</p>}{unresolved.length > 0 && <div className="operation-warning" role="alert"><strong>An earlier action has an uncertain outcome.</strong><p>Inspect the terminal before sending more input. This warning survives a controller restart.</p>{unresolved.map((operation) => <p key={operation.operation_id}><span>{operation.kind}: {operation.state}</span><code>{operation.operation_id}</code><button disabled={!connected || busy} onClick={() => onAcknowledge(operation.operation_id)}>Acknowledge after inspection</button></p>)}</div>}<div className="output-heading"><span>Terminal text snapshot</span><button className="icon-button" aria-label={`Refresh ${session.id} output`} disabled={!connected || !session.address} onClick={() => setReload((n) => n + 1)}><Icon name="refresh" /></button></div><pre className="terminal-output">{read?.text || (session.address ? "No output captured yet." : "The session is waiting to start.")}</pre>{read && !read.complete && <p className="small">Partial output: {read.why || read.how}.</p>}{error && <p className="form-error" role="alert">{error}</p>}<label className="send-box">Send to session<textarea value={draft} onChange={(event) => onDraft(event.target.value)} placeholder="Text is pasted into this session and submitted." disabled={!active || busy || !connected} rows={3} /></label><div className="session-actions"><button className="primary" disabled={!active || busy || !connected || !draft.trim()} onClick={() => onAction("send", draft)}>Send</button><button disabled={!active || busy || !connected} onClick={() => onAction("interrupt")}>Interrupt</button><button className="danger" disabled={stopped.has(session.launch_state) || busy || !connected} onClick={() => onAction("kill")}>{session.launch_state === "queued" ? "Remove from queue" : "End session"}</button></div><p className="small">Closing this view leaves the session running. Refresh reads its screen; live terminal attachment is not available in this build.</p></div>;
}

function Workflows({ workflows, connected, busy, onAction, onSession }: { workflows: Workflow[]; connected: boolean; busy: Record<string, boolean>; onAction: (workflow: Workflow, action: "cancel" | "approve", node?: string) => void; onSession: (id: string) => void }) {
  if (!workflows.length) return <div className="empty"><Icon name="kanban" /><h3>No workflows yet.</h3><p>Submit a graph with <code>goblinsd --state-dir PATH workflow submit --id NAME --file graph.json</code>. Its dependencies and approval gates appear here.</p></div>;
  return <div className="workflow-list">{workflows.map((workflow) => <article className="workflow-card" key={workflow.id}>
    <header><h3>{workflow.title || workflow.id}</h3><span className={`status ${workflow.state}`}>{workflow.state === "succeeded" ? "Steps finished" : workflow.state.replaceAll("_", " ")}</span></header>
    <ol>{workflow.nodes.map((node) => <li key={node.id}><div className="node-heading"><strong>{node.id}</strong><span className={`status ${node.state}`}>{node.state === "succeeded" ? "Command exited 0" : node.state.replaceAll("_", " ")}</span></div>
      {node.depends_on.length > 0 && <p className="small">After {node.depends_on.join(", ")}</p>}
      {node.approval_message && <p>{node.approval_message}</p>}{node.last_error && <p className="wait-reason">{node.last_error}</p>}
      <div className="node-actions">{node.session_id && <button onClick={() => onSession(node.session_id!)}>Open session</button>}{node.state === "awaiting_approval" && <button className="primary" disabled={!connected || busy[`workflow:${workflow.id}`]} onClick={() => onAction(workflow, "approve", node.id)}>Approve</button>}</div>
    </li>)}</ol><footer><span className="small">Verification: {workflow.verification.replaceAll("_", " ")}</span>{!["cancelled", "failed", "succeeded"].includes(workflow.state) && <button className="danger" disabled={!connected || busy[`workflow:${workflow.id}`]} onClick={() => onAction(workflow, "cancel")}>Cancel workflow</button>}</footer>
  </article>)}</div>;
}
