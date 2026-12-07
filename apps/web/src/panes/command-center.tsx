import { useId, useState } from "react";
import { VisualMessage } from "./visual-message";
import type { OwnerAnswer, OwnerQuestion } from "../workspace-api";
import { message } from "../workspace-state";
import { GoblinPortrait } from "../GoblinArt";
import { Icon } from "../Icon";
import { useRemote, useWorkspace } from "../workspace-state";
import { ErrorText, IconButton, Status, Toolbar } from "./shared";

function QuestionCard({ card, project, disabled, refresh }: {
  card: OwnerQuestion; project: string; disabled: boolean; refresh: () => void;
}) {
  const { api } = useWorkspace();
  const radioGroup = useId();
  const [choice, setChoice] = useState<number | null>(card.recommended);
  const [custom, setCustom] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const answer = async (value: OwnerAnswer) => {
    setBusy(true);
    setError("");
    try {
      await api.answerQuestion(card, value);
    } catch (err) {
      setError(message(err));
    } finally {
      refresh();
      setBusy(false);
    }
  };
  return <article className="attention-card">
    <small>{project}</small>
    <VisualMessage text={card.prompt} streaming={false} readOnly />
    <fieldset disabled={disabled || busy || !!card.answer}>
      <legend>Your decision</legend>
      {card.choices.map((label, index) => <label key={index}>
        <input type="radio" name={radioGroup} checked={choice === index} onChange={() => setChoice(index)} />
        {label}{index === card.recommended && " (recommended)"}
      </label>)}
      <label><input type="radio" name={radioGroup} checked={choice === null} onChange={() => setChoice(null)} />Custom answer</label>
      {choice === null && <textarea aria-label="Custom answer" value={custom} onChange={e => setCustom(e.target.value)} />}
      <button disabled={choice === null && !custom.trim()} onClick={() => void answer(choice === null ? {kind: "custom", text: custom.trim()} : {kind: "choice", index: choice})}>Send decision</button>
      <button onClick={() => void answer({kind: "skip"})}>Skip</button>
    </fieldset>
    <ErrorText>{error}</ErrorText>
  </article>;
}

export function CommandCenterPane() {
  const { api, projects, connected, openProject } = useWorkspace();
  const tasks = useRemote("attention:tasks", (signal) => api.tasks(signal), 2500);
  const approvals = useRemote("attention:approvals", (signal) => api.approvals(signal), 2500);
  const questions = useRemote("attention:questions", signal => api.questions(signal), 2500);
  const pendingQuestions = (questions.value || []).filter(card => !card.answer);
  const answered = (questions.value || []).filter(card => card.answer);
  const attention = (tasks.value || []).filter((task) => ["uncertain", "needs_attention"].includes(task.state)).sort((a, b) => Number(b.state === "uncertain") - Number(a.state === "uncertain") || a.updated_at_ms - b.updated_at_ms || a.id.localeCompare(b.id));
  const pending = (approvals.value || []).filter((approval) => approval.state === "awaiting_approval").sort((a, b) => a.created_at_ms - b.created_at_ms || a.operation_id.localeCompare(b.operation_id));
  const name = (id: string) => projects.find((project) => project.id === id)?.name || id;
  const registered = (id: string) => projects.some((project) => project.id === id);
  const stale = !connected || !!tasks.error || !!approvals.error || !!questions.error;
  return (
    <section className="pane attention-pane" aria-label="Command Center">
      <Toolbar><strong>Command Center</strong><span className="toolbar-spacer" /><IconButton icon="refresh" title="Refresh attention" onClick={() => { tasks.refresh(); approvals.refresh(); questions.refresh(); }} /></Toolbar>
      <div className="scroll-pane attention-content">
        <header className="attention-heading"><GoblinPortrait role="ceo" motion={!stale && (pendingQuestions.length || pending.length || attention.length) ? "attention" : undefined} /><div><h2>Decisions for you</h2><p>Only questions, authorization requests and blocked work requiring your intervention. Routine progress stays in the project board.</p></div></header>
        {stale && <p role="status" className="callout">Attention feed unavailable or stale. Reconnect before taking action.</p>}
        <ErrorText>{tasks.error || approvals.error}</ErrorText>
        <ErrorText>{questions.error}</ErrorText>
        {pendingQuestions.map(card => <QuestionCard key={JSON.stringify([card.project_id, card.id])} card={card} project={name(card.project_id)} disabled={!connected || !!questions.error || !registered(card.project_id)} refresh={questions.refresh} />)}
        {answered.length > 0 && <details><summary>Decision history ({answered.length})</summary>
          {answered.map(card => <article key={JSON.stringify([card.project_id, card.id])}><small>{name(card.project_id)}</small><VisualMessage text={card.prompt} streaming={false} readOnly />
            <p>{card.answer?.kind === "choice" ? card.choices[card.answer.index] : card.answer?.kind === "custom" ? card.answer.text : "Skipped"}</p>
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
        {tasks.loading || approvals.loading || questions.loading ? <p role="status" className="muted">Loading attention…</p> : !stale && !questions.error && !pendingQuestions.length && !pending.length && !attention.length ? <p role="status" className="muted">No decisions currently required.</p> : null}
      </div>
    </section>
  );
}
