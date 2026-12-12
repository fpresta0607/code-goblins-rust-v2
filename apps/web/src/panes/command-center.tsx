import { useId, useRef, useState } from "react";
import { VisualMessage } from "./visual-message";
import type { AcpPermission, DecisionAnnotation, OwnerAnswer, OwnerDecision, OwnerQuestion } from "../workspace-api";
import { message, useViewState } from "../workspace-state";
import type { AnnotationTarget } from "../visual-schema";
import { GoblinPortrait } from "../GoblinArt";
import { MetadataLine, QuietStatus } from "../design-system/primitives";
import { Icon } from "../Icon";
import { useRemote, useWorkspace } from "../workspace-state";
import { ErrorText, IconButton, Status, Toolbar } from "./shared";

function RecordedDecision({ card }: {card: OwnerQuestion}) {
  const answer = card.answer;
  if (!answer) return null;
  const decision = answer.kind === "annotated" ? answer.decision : answer;
  return <><p>{decision.kind === "choice" ? card.choices[decision.index] : decision.kind === "custom" ? decision.text : "Skipped"}</p>{answer.kind === "annotated" && <section aria-label="Recorded annotations"><h4>Annotations</h4><ul>{answer.annotations.map((annotation, i) => <li key={annotation.target + ":" + i}><strong>{annotation.label}</strong><p>{annotation.note}</p></li>)}</ul></section>}</>;
}

function QuestionCard({ card, project, disabled, refresh }: {
  card: OwnerQuestion; project: string; disabled: boolean; refresh: () => void;
}) {
  const { api } = useWorkspace();
  const radioGroup = useId();
  const [draft, patch] = useViewState("decision:" + JSON.stringify([card.project_id, card.id]), {
    choice: card.recommended,
    custom: "",
    annotations: [] as DecisionAnnotation[],
    target: null as AnnotationTarget | null,
    note: "",
    pending: null as OwnerAnswer | null,
  });
  const { choice, custom, annotations, target, note, pending } = draft;
  const setChoice = (value: number | null) => patch({choice: value});
  const setCustom = (value: string) => patch({custom: value});
  const locked = useRef(false);
  const noteRef = useRef<HTMLTextAreaElement>(null);
  const annotate = (next: AnnotationTarget) => {
    if (disabled || busy || pending || target || annotations.length >= 16) return;
    patch({target: next});
    requestAnimationFrame(() => noteRef.current?.focus());
  };
  const addNote = () => {
    if (disabled || busy || pending || !target || !note.trim() || annotations.length >= 16) return;
    if (new TextEncoder().encode(note.trim()).length > 2048) {
      setError("Annotation exceeds 2048 UTF-8 bytes."); return;
    }
    patch({annotations: [...annotations, {...target, note: note.trim()}], note: "", target: null});
    setError("");
  };
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const answer = async (value: OwnerDecision) => {
    if (locked.current || disabled || target || note.trim()) return;
    locked.current = true;
    setBusy(true);
    setError("");
    try {
      const payload: OwnerAnswer = pending ?? (annotations.length ? {kind: "annotated", decision: value, annotations} : value);
      patch({pending: payload});
      await api.answerQuestion(card, payload);
      patch({annotations: [], target: null, note: "", custom: "", pending: null});
    } catch (err) {
      setError(message(err));
    } finally {
      refresh();
      locked.current = false;
      setBusy(false);
    }
  };
  return <article className="attention-card decision-card">
    <header className="decision-card-heading"><GoblinPortrait role="ceo" /><div><small>{project}</small><h3>Human decision</h3></div><Status value="awaiting_approval" /></header>
    <VisualMessage text={card.prompt} streaming={false} readOnly projectId={card.project_id} onAnnotate={disabled || busy || pending || target || annotations.length >= 16 ? undefined : annotate} />
    {target && <div className="decision-annotation-editor">
      <strong>Annotating: {target.label}</strong>
      <textarea ref={noteRef} aria-label="Component annotation" value={note} maxLength={2048} disabled={disabled || busy} onChange={e => patch({note: e.target.value})} placeholder="Describe what should change or what needs clarification…" />
      <div className="decision-actions"><button type="button" disabled={disabled || busy || !note.trim()} onClick={addNote}>Add annotation</button><button type="button" disabled={busy} onClick={() => patch({target: null, note: ""})}>Cancel annotation</button></div>
    </div>}
    {annotations.length > 0 && <section className="decision-annotation-list" aria-label="Draft annotations"><h4>Feedback ({annotations.length}/16)</h4><ol>{annotations.map((item, i) => <li key={item.target + ":" + i}><strong>{item.label}</strong><p>{item.note}</p><button type="button" disabled={disabled || busy || !!pending} aria-label={"Remove annotation " + (i + 1)} onClick={() => patch({annotations: annotations.filter((_, j) => i !== j)})}>Remove</button></li>)}</ol></section>}
    <fieldset disabled={disabled || busy || !!card.answer || !!pending}>
      <legend>Your decision</legend>
      {card.choices.map((label, index) => <div className="decision-option" key={index}><label>
        <input type="radio" name={radioGroup} checked={choice === index} onChange={() => setChoice(index)} />
        {label}{index === card.recommended && " (recommended)"}
      </label><button type="button" disabled={!!target || annotations.length >= 16} aria-label={"Annotate choice " + label} onClick={() => annotate({target: "choice:" + index, label})}>＋</button></div>)}
      <label><input type="radio" name={radioGroup} checked={choice === null} onChange={() => setChoice(null)} />Custom answer</label>
      {choice === null && <textarea aria-label="Custom answer" value={custom} maxLength={8192} onChange={e => setCustom(e.target.value)} />}
      <p className="muted small">Annotations are sent with your decision. They never authorize a tool or change a file.</p>
      <div className="decision-actions"><button className="primary" disabled={!!target || !!note.trim() || (choice === null && !custom.trim())} onClick={() => void answer(choice === null ? {kind: "custom", text: custom.trim()} : {kind: "choice", index: choice})}>Send decision</button>
      <button disabled={!!target || !!note.trim()} onClick={() => void answer({kind: "skip"})}>Skip</button></div>
    </fieldset>
    {pending && <div className="callout"><p>Decision submission may have reached the controller. Retry sends the same answer and annotations.</p><button type="button" disabled={disabled || busy} onClick={() => void answer(pending.kind === "annotated" ? pending.decision : pending)}>Retry decision</button></div>}
    <ErrorText>{error}</ErrorText>
  </article>;
}

function AcpPermissionCard({ card, disabled, refresh }: {
  card: AcpPermission; disabled: boolean; refresh: () => void;
}) {
  const { api } = useWorkspace();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [choice, setChoice] = useState<{ index: number | null } | null>(null);
  const locked = useRef(false);
  const decide = async (index: number | null) => {
    if (disabled || locked.current) return;
    locked.current = true;
    setBusy(true);
    setError("");
    const exact = choice ?? { index };
    setChoice(exact);
    try {
      await api.decideAcpPermission(card, exact.index);
      refresh();
    } catch (err) {
      setError(message(err));
    } finally {
      locked.current = false;
      setBusy(false);
    }
  };
  const unavailable = disabled || busy;
  return <article className="attention-card decision-card">
    <header className="decision-card-heading"><GoblinPortrait role="planner" /><div>
      <small>ACP · {card.chat_id}</small><h3>Agent permission request</h3>
    </div><Status value="awaiting_approval" /></header>
    <p><strong>{card.title}</strong> ({card.tool_kind})</p>
    {card.command !== null && <pre><bdi dir="ltr">{card.command}</bdi></pre>}
    <p className="muted small">Runs in <code><bdi dir="ltr" className="whitespace-break-spaces">{JSON.stringify(card.folder)}</bdi></code></p>
    {card.paths.map(path => <p key={path} className="muted small"><code><bdi dir="ltr" className="whitespace-break-spaces">{JSON.stringify(path)}</bdi></code></p>)}
    {card.changes.map((change, index) => <pre key={index}><bdi dir="ltr">{JSON.stringify(change)}</bdi></pre>)}
    {card.raw_input !== null && <pre className="whitespace-break-spaces wrap-anywhere"><bdi dir="ltr">{card.raw_input}</bdi></pre>}
    {!card.is_whole && <div className="callout"><p>This request could not be shown whole, so it can only be declined.</p></div>}
    <p className="muted small">Agent-reported description. A choice applies only to this request. No persistent permission is granted.</p>
    {!choice && <div className="decision-actions">
      {card.options.filter(option => option.kind !== "allow_once" || card.is_whole).map(option => <button type="button" key={option.index}
        disabled={unavailable} onClick={() => void decide(option.index)}>
        {option.kind === "allow_once" ? "Allow once" : "Reject once"} · {option.label}
      </button>)}
      <button type="button" disabled={unavailable} onClick={() => void decide(null)}>Cancel request</button>
    </div>}
    {choice && <div className="callout"><p>Choice submitted or awaiting confirmation. Recording a choice does not prove execution.</p>
      <button type="button" disabled={unavailable} onClick={() => void decide(choice.index)}>Retry same choice</button>
    </div>}
    <ErrorText>{error}</ErrorText>
  </article>;
}

export function CommandCenterPane() {
  const { api, projects, connected, openProject } = useWorkspace();
  const tasks = useRemote("attention:tasks", (signal) => api.tasks(signal), 2500);
  const approvals = useRemote("attention:approvals", (signal) => api.approvals(signal), 2500);
  const questions = useRemote("attention:questions", signal => api.questions(signal), 2500);
  const permissions = useRemote("attention:acp-permissions", signal => api.acpPermissions(signal), 2500);
  const pendingPermissions = permissions.value || [];
  const pendingQuestions = (questions.value || []).filter(card => !card.answer);
  const answered = (questions.value || []).filter(card => card.answer);
  const attention = (tasks.value || []).filter((task) => ["uncertain", "needs_attention"].includes(task.state)).sort((a, b) => Number(b.state === "uncertain") - Number(a.state === "uncertain") || a.updated_at_ms - b.updated_at_ms || a.id.localeCompare(b.id));
  const pending = (approvals.value || []).filter((approval) => approval.state === "awaiting_approval").sort((a, b) => a.created_at_ms - b.created_at_ms || a.operation_id.localeCompare(b.operation_id));
  const count=pendingQuestions.length+pendingPermissions.length+pending.length+attention.length;
  const name = (id: string) => projects.find((project) => project.id === id)?.name || id;
  const registered = (id: string) => projects.some((project) => project.id === id);
  const stale = !connected || !!tasks.error || !!approvals.error || !!questions.error || !!permissions.error;
  return (
    <section className="pane attention-pane" aria-label="Command Center">
      <Toolbar><strong>Command Center</strong><span className="toolbar-spacer" /><IconButton icon="refresh" title="Refresh attention" onClick={() => { tasks.refresh(); approvals.refresh(); questions.refresh(); permissions.refresh(); }} /></Toolbar>
      <div className="scroll-pane attention-content">
        <header className="attention-heading"><GoblinPortrait role="ceo" motion={!stale && (pendingQuestions.length || pendingPermissions.length || pending.length || attention.length) ? "attention" : undefined} /><div><h2>Decisions for you</h2><p><MetadataLine items={[stale?"Last reported":count===0?"All clear":count+" "+(count===1?"item":"items"),!stale&&count>0?<QuietStatus tone="attention">Needs your attention</QuietStatus>:null]}/></p></div></header>
        {stale && <p role="status" className="callout">Attention feed unavailable or stale. Reconnect before taking action.</p>}
        <ErrorText>{tasks.error || approvals.error}</ErrorText>
        <ErrorText>{questions.error || permissions.error}</ErrorText>
        {pendingPermissions.map(card => <AcpPermissionCard key={JSON.stringify([card.chat_id,card.turn_id,card.id])} card={card} disabled={stale || permissions.loading} refresh={permissions.refresh} />)}
        {pendingQuestions.map(card => <QuestionCard key={JSON.stringify([card.project_id, card.id])} card={card} project={name(card.project_id)} disabled={!connected || !!questions.error || !registered(card.project_id)} refresh={questions.refresh} />)}
        {answered.length > 0 && <details><summary>Decision history ({answered.length})</summary>
          {answered.map(card => <article key={JSON.stringify([card.project_id, card.id])}><small>{name(card.project_id)}</small><VisualMessage text={card.prompt} streaming={false} readOnly projectId={card.project_id} />
            <RecordedDecision card={card} />
          </article>)}
        </details>}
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
            <header><GoblinPortrait role="builder" motion={stale ? undefined : "attention"} /><div><small>{name(task.project_id)}</small><h3>{task.title}</h3></div><Status value={task.state} /></header>
            <p>{task.last_error || "This task cannot continue without your intervention."}</p>
            <button disabled={stale || !registered(task.project_id)} onClick={() => openProject(task.project_id, "tasks", task.id)}><Icon name="task" /> Inspect task</button>
          </article>
        ))}
        {tasks.loading || approvals.loading || questions.loading || permissions.loading ? <p role="status" className="muted">Loading attention…</p> : !stale && !questions.error && !pendingQuestions.length && !pendingPermissions.length && !pending.length && !attention.length ? <p role="status" className="muted">No decisions currently required.</p> : null}
      </div>
    </section>
  );
}
