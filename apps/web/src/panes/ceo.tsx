import { useRef, useState } from "react";
import { GoblinPortrait } from "../GoblinArt";
import { message, uniqueId, useRemote, useWorkspace } from "../workspace-state";
import type { PortfolioSpec } from "../workspace-api";
import { ErrorText, Toolbar } from "./shared";
import { MobileDevicesPane } from "./mobile-devices";
import { PortfolioGraph } from "./portfolio-graph";

export function CeoPane() {
  const { api, projects, chats, connected, openProject, catalog, refresh, open } = useWorkspace();
  const binding = useRemote("portfolio:ceo", signal => api.ceo(signal), 2500);
  const tasks = useRemote("portfolio:tasks", signal => api.tasks(signal), 2500);
  const plans = useRemote("portfolio:plans", signal => api.portfolioPlans(signal), 2500);
  const proposals = useRemote("portfolio:proposals", signal => api.portfolioProposals(signal), 5000);
  const [draft, setDraft] = useState("");
  const [selected, setSelected] = useState("");
  const [setupProject, setSetupProject] = useState("");
  const [setupProfile, setSetupProfile] = useState("");
  const inFlight = useRef(false);
  const profiles = (catalog?.document.harnesses || []).filter(item => item.enabled && Array.isArray(item.capabilities) && item.capabilities.includes("structured_chat"));
  const projectId = setupProject || projects[0]?.id || "";
  const profileId = setupProfile || profiles[0]?.id || "";
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const candidates = chats.flatMap(chat => {
    const project = projects.find(p => p.cwd === chat.cwd);
    return project ? [{ chat, project }] : [];
  });
  const selectedChat = candidates.find(item => item.chat.id === selected);
  const ceo = binding.value;
  const assign = async () => {
    if (!selectedChat) return;
    setBusy(true);
    setError("");
    try {
      await api.bindCeo({project_id: selectedChat.project.id, chat_id: selectedChat.chat.id});
    } catch (err) {
      setError(message(err));
    } finally {
      binding.refresh();
      setBusy(false);
    }
  };
  const initialize = async () => {
    if (!connected || busy || inFlight.current || binding.loading || binding.error) return;
    if (!ceo && (!projectId || !profileId)) return;
    inFlight.current = true;
    setBusy(true); setError("");
    try {
      const target = ceo || await api.setupCeo(projectId, profileId);
      await api.startCeo(target);
      refresh();
      openProject(target.project_id, "chat", target.chat_id);
    } catch (err) { setError(message(err)); }
    finally { inFlight.current = false; setBusy(false); binding.refresh(); refresh(); }
  };
  const startDraft = () => setDraft(JSON.stringify({
    id: uniqueId("plan"), title: "Cross-project development", max_active: 1,
    nodes: projects.slice(0, 3).map((project, index) => ({
      id: `task-${index + 1}`, priority: 100 - index, depends_on: [],
      task: { project_id: project.id, title: "", instruction: "", base: "HEAD",
        worker: { selection: { mode: "auto" } }, reviewer: { selection: { mode: "auto" } },
        gate: { argv: [] }, repair_budget: { total: 3, per_signature: 3 } },
    })),
  }, null, 2));
  const loadProposal = async (id: string) => {
    if (draft && !window.confirm("Replace your current plan draft with this CEO proposal?")) return;
    setBusy(true); setError("");
    try { setDraft(JSON.stringify((await api.portfolioProposal(id)).spec, null, 2)); }
    catch (err) { setError(message(err)); }
    finally { setBusy(false); }
  };
  const submitPlan = async () => {
    setBusy(true); setError("");
    try {
      const spec = JSON.parse(draft) as PortfolioSpec;
      if (!window.confirm("Authorize this graph to start development tasks using the selected account and verification policies?")) return;
      await api.submitPortfolioPlan(spec); setDraft("");
    } catch (err) { setError(message(err)); }
    finally { setBusy(false); plans.refresh(); }
  };
  const stopPlan = async (id: string) => {
    if (!window.confirm("Stop future tasks and recurring runs? Already dispatched tasks will continue.")) return;
    setBusy(true); setError("");
    try { await api.stopPortfolioPlan(id); }
    catch (err) { setError(message(err)); }
    finally { setBusy(false); plans.refresh(); }
  };
  return <section className="pane scroll-pane" aria-label="Portfolio CEO">
    <Toolbar><strong>Portfolio CEO</strong></Toolbar>
    <div className="attention-content">
      <ErrorText>{error || binding.error || tasks.error || plans.error || proposals.error}</ErrorText>
      {ceo ? <article className="attention-card">
        <h3>Goblin CEO</h3>
        <p>Your coordinator is assigned. Existing work and conversations remain intact across restarts.</p>
        <button className="primary" onClick={() => openProject(ceo.project_id, "chat", ceo.chat_id)}>Open CEO conversation</button>
        {chats.some(chat => chat.id === ceo.chat_id && !chat.turns.length) && <button disabled={!connected || busy} onClick={() => void initialize()}>Start CEO session</button>}
      </article>
        : !binding.loading && !binding.error && <div className="compact-form">
          <div className="setup-title"><GoblinPortrait role="ceo" /><div><h3>Meet your CEO</h3><p>Coordinate the workshop, delegate authorized work and surface decisions only when needed.</p></div></div>
          <label>Home project<select value={projectId} disabled={busy} onChange={e => setSetupProject(e.target.value)}>{projects.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}</select></label>
          <label>CEO agent profile<select value={profileId} disabled={busy} onChange={e => setSetupProfile(e.target.value)}>{profiles.length ? profiles.map(item => <option key={item.id} value={item.id}>{item.label || item.name || item.id}</option>) : <option value="">Configure an agent first</option>}</select></label>
          <button className="primary" disabled={!connected || busy || !projectId || !profileId} onClick={() => void initialize()}>Create and start CEO</button>
          {!profiles.length && <button onClick={() => open("connections")}>Configure agents & accounts</button>}
          <p className="muted small">Starts one initial coordination turn using the selected local agent profile. Reopening Home does not send it again.</p>
          <hr />
          <h4>Or use an existing conversation</h4>
          <label>CEO conversation<select value={selected} onChange={e => setSelected(e.target.value)}>
            <option value="">Select a conversation</option>
            {candidates.map(({chat, project}) => <option key={chat.id} value={chat.id}>{project.name} · {chat.title || chat.id}</option>)}
          </select></label>
          <p>This conversation will serve as CEO across projects. Its existing tool permissions still apply.</p>
          <button disabled={!selectedChat || !connected || busy} onClick={() => void assign()}>Assign CEO</button>
        </div>}
      <article className="attention-card">
        <h3>Portfolio execution</h3>
        <p>Priority graphs across projects. A recorded Ready task unlocks dependent work; scheduled runs never replay a missing claim.</p>
        <p className="muted small">A dependency waits for local verification; it does not automatically merge a predecessor's changes. Split independent work into separate tasks and explicitly integrate changes before dependent tasks require them.</p>
        <button disabled={!connected || busy || projects.length === 0} onClick={startDraft}>New portfolio plan</button>
        {proposals.value?.length ? <details open>
          <summary>CEO proposals ({proposals.value.length})</summary>
          <p className="muted small">Proposals are untrusted suggestions, not authorization. Review every project, command, dependency, and account before starting.</p>
          {proposals.value.map(proposal => <div className="compact-form" key={proposal.id}>
            <strong>{proposal.title}</strong>
            <p>{proposal.node_count} tasks · {proposal.project_ids.join(", ")}</p>
            {plans.value?.some(plan => plan.id === proposal.plan_id) ? <p>Plan ID already in use</p>
              : <button type="button" disabled={!connected || busy} onClick={() => void loadProposal(proposal.id)}>Review proposal</button>}
          </div>)}
        </details> : null}
        {draft && <form className="compact-form" onSubmit={e => { e.preventDefault(); void submitPlan(); }}>
          <label>Plan JSON<textarea rows={12} value={draft} onChange={e => setDraft(e.target.value)} spellCheck={false} /></label>
          <p className="muted small">Fill in each title, instruction and verification command. Optional repeat uses runs and interval_seconds; deadline_ms and not_before_ms are UTC Unix milliseconds.</p>
          <button className="primary" disabled={!connected || busy}>Authorize plan</button>
          <button type="button" onClick={() => setDraft("")}>Discard draft</button>
        </form>}
      </article>
      {plans.value?.map(plan => <article className="attention-card" key={plan.id}>
        <h3>{plan.title}</h3>
        <p>{plan.stopped ? "Future dispatch stopped" : `Active task threshold: ${plan.max_active}`} · Run {plan.runs.length} of {plan.total_runs}</p>
        {plan.deadline_ms != null && <p>Deadline: {new Date(plan.deadline_ms).toLocaleString()}</p>}
        {plan.runs.map(run => <details key={run.number} open={run.number === plan.runs.length}>
          <summary>Run {run.number}{run.completed_at_ms != null ? " · Ready" : ""}</summary>
          <PortfolioGraph nodes={run.nodes} connected={connected && !plans.error} open={node => openProject(node.project_id, "tasks", node.task_id)} />
          {run.nodes.map(node => <div className="compact-form" key={node.id}>
            <strong>{node.title}</strong>
            <p>{node.task_state || node.phase}{node.reason ? ` · ${node.reason}` : ""}</p>
            {node.depends_on.length > 0 && <p>After: {node.depends_on.join(", ")}</p>}
            {node.phase === "linked" && <button onClick={() => openProject(node.project_id, "tasks", node.task_id)}>Inspect task</button>}
          </div>)}
        </details>)}
        {!plan.stopped && <button disabled={!connected || busy} onClick={() => void stopPlan(plan.id)}>Stop future dispatch</button>}
      </article>)}
      <MobileDevicesPane />
      {projects.map(project => {
        const work = tasks.value?.filter(task => task.project_id === project.id);
        return <article className="attention-card" key={project.id}>
          <h3>{project.name}</h3>
          {work && <p>{work.length} tasks · {work.filter(task => ["needs_attention","uncertain"].includes(task.state)).length} need attention</p>}
          <button onClick={() => openProject(project.id, "tasks")}>Open tasks</button>
        </article>;
      })}
    </div>
  </section>;
}
