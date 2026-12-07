import { useState } from "react";
import { Icon } from "../Icon";
import { GoblinPortrait, type GoblinRole } from "../GoblinArt";
import type { RouteSelection, TaskRecord } from "../workspace-api";
import {
  message,
  uniqueId,
  useRemote,
  useViewState,
  useWorkspace,
} from "../workspace-state";
import { ErrorText, Status, type PaneProps } from "./shared";

const selection = (id: string): RouteSelection =>
  id ? { mode: "explicit", profile_id: id } : { mode: "auto" };
const stages = ["plan", "implement", "verify", "review"];
const taskRole = (state: string): GoblinRole =>
  state === "planning" ? "planner" : state === "verifying" ? "tester" :
    state === "reviewing" ? "reviewer" : state === "ready" ? "finisher" : "builder";
const paths = (text: string) =>
  text
    .split("\n")
    .map((path) => path.trim())
    .filter(Boolean);

function ResumeTask({
  task,
  viewId,
  refresh,
}: {
  task: TaskRecord;
  viewId: string;
  refresh: () => void;
}) {
  const { api, connected } = useWorkspace();
  const [state, patch] = useViewState(`${viewId}:resume:${task.id}`, {
    instruction: "",
    reset: false,
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const resume = async () => {
    if (
      state.reset &&
      !window.confirm(
        "Start a new repair budget for this task? Its previous repair history will stay recorded. This allows up to 3 more repairs.",
      )
    )
      return;
    setBusy(true);
    setError("");
    try {
      await api.resumeTask(task.id, {
        ...(state.instruction.trim()
          ? { instruction: state.instruction.trim() }
          : {}),
        reset_repair_budget: state.reset,
      });
      patch({ instruction: "", reset: false });
    } catch (error) {
      setError(message(error));
    } finally {
      refresh();
      setBusy(false);
    }
  };
  return (
    <details className="task-resume">
      <summary>Resume after inspection</summary>
      <form
        className="compact-form"
        onSubmit={(event) => {
          event.preventDefault();
          void resume();
        }}
      >
        <ErrorText>{error}</ErrorText>
        <label>
          Repair instruction (optional)
          <textarea
            value={state.instruction}
            onChange={(event) => patch({ instruction: event.target.value })}
            rows={2}
            placeholder="Leave empty to rerun verification"
          />
        </label>
        <p className="muted small">
          An instruction starts a bounded repair. Without one, the task starts
          fresh verification. Resolve active work and tool approvals first.
        </p>
        <label className="check">
          <input
            type="checkbox"
            checked={state.reset}
            onChange={(event) => patch({ reset: event.target.checked })}
          />
          Renew the repair budget and retain its history
        </label>
        <button className="primary" disabled={!connected || busy}>
          {busy
            ? "Resuming…"
            : state.instruction.trim()
              ? "Resume with repair"
              : "Resume verification"}
        </button>
      </form>
    </details>
  );
}

export function TaskBoard({ view, project }: PaneProps) {
  const { api, catalog, connected, refresh, notify, openProject } =
    useWorkspace();
  const tasks = useRemote(
    `tasks:${project.id}`,
    (signal) => api.tasks(signal),
    2500,
  );
  const skills = useRemote(
    `task-skills:${project.id}:${connected}`,
    (signal) => api.taskSkills(project.id, signal),
  );
  const [state, patch] = useViewState(`${view.view_id}:tasks`, {
    show: false,
    id: uniqueId("task"),
    title: "",
    instruction: "",
    worker: "",
    reviewer: "",
    workerModel: "",
    reviewerModel: "",
    skills: "",
    reviewerRuntimePaths: "",
    reviewerCredentialPaths: "",
    reviewerCredentialWrites: false,
    program: "",
    args: "",
    base: "HEAD",
  });
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const profiles =
    catalog?.document.harnesses.filter(
      (item) =>
        item.enabled === true &&
        Array.isArray(item.capabilities) &&
        item.capabilities.includes("structured_chat"),
    ) || [];
  const local =
    tasks.value?.filter((task) => task.project_id === project.id && (view.kind !== "tasks" || !view.reference_id || task.id === view.reference_id)) || [];
  const reviewer = profiles.find((profile) => profile.id === state.reviewer);
  const privateReviewerHome =
    !reviewer || ["claude_code", "pi"].includes(String(reviewer.vendor));
  const create = async () => {
    setBusy("create");
    setError("");
    try {
      await api.createTask({
        id: state.id,
        project_id: project.id,
        title: state.title.trim(),
        instruction: state.instruction.trim(),
        base: state.base.trim() || "HEAD",
        worker: {
          selection: selection(state.worker),
          ...(state.workerModel.trim()
            ? { model: state.workerModel.trim() }
            : {}),
        },
        reviewer: {
          selection: selection(state.reviewer),
          ...(state.reviewerModel.trim()
            ? { model: state.reviewerModel.trim() }
            : {}),
          ...(paths(state.reviewerRuntimePaths).length ||
          paths(state.reviewerCredentialPaths).length
            ? {
                sandbox: {
                  mode: "project_readonly" as const,
                  network: "shared" as const,
                  runtime_readonly_paths: paths(state.reviewerRuntimePaths),
                  credential_mounts: paths(state.reviewerCredentialPaths).map(
                    (path) => ({
                      path,
                      writable: state.reviewerCredentialWrites,
                    }),
                  ),
                },
              }
            : {}),
        },
        gate: {
          argv: [
            state.program.trim(),
            ...state.args.split("\n").filter(Boolean),
          ],
        },
        repair_budget: { per_signature: 3, total: 3 },
        skills: paths(state.skills || ""),
      });
      patch({ show: false, id: uniqueId("task"), title: "", instruction: "" });
      tasks.refresh();
      refresh();
      notify("Task queued in its own worktree.");
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  const act = async (task: TaskRecord, action: "cancel" | "cleanup") => {
    if (
      !window.confirm(
        action === "cancel"
          ? `Cancel ${task.title} and stop its unfinished work? Files will be retained.`
          : `Remove the retained worktree for ${task.title}? The server will refuse removal if it still contains uncommitted changes or active work.`,
      )
    )
      return;
    setBusy(task.id);
    setError("");
    try {
      await api.taskAction(task.id, action);
      tasks.refresh();
      refresh();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  return (
    <section className="autonomous-tasks" aria-label="Development tasks">
      <header className="task-section-header">
        <h3>
          Development tasks <span>{local.length}</span>
        </h3>
        <button
          className="primary"
          disabled={!connected}
          onClick={() => patch({ show: !state.show })}
        >
          <Icon name="plus" />
          New task
        </button>
      </header>
      <ErrorText>{tasks.error || error}</ErrorText>
      {state.show && (
        <form
          className="compact-form task-create"
          onSubmit={(event) => {
            event.preventDefault();
            void create();
          }}
        >
          <label>
            Task title
            <input
              value={state.title}
              onChange={(event) => patch({ title: event.target.value })}
              required
              placeholder="Add a settings page"
            />
          </label>
          <label>
            Task instruction
            <textarea
              value={state.instruction}
              onChange={(event) => patch({ instruction: event.target.value })}
              rows={3}
              required
              placeholder="Describe the outcome and acceptance criteria…"
            />
          </label>
          <div className="compact-row">
            <label>
              Worker
              <select
                aria-label="Task worker"
                value={state.worker}
                onChange={(event) => patch({ worker: event.target.value })}
              >
                <option value="">Automatic routing</option>
                {profiles.map((profile) => (
                  <option key={profile.id} value={profile.id}>
                    {profile.label || profile.id}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Independent reviewer
              <select
                aria-label="Task reviewer"
                value={state.reviewer}
                onChange={(event) => patch({ reviewer: event.target.value })}
              >
                <option value="">Automatic routing</option>
                {profiles.map((profile) => (
                  <option key={profile.id} value={profile.id}>
                    {profile.label || profile.id}
                  </option>
                ))}
              </select>
            </label>
          </div>
          {privateReviewerHome && (
            <p className="callout small">
              {reviewer
                ? "This reviewer uses"
                : "Claude Code and Pi reviewers use"}{" "}
              a private HOME inside a Linux read-only sandbox. A host login
              alone does not make its credentials available there. Add the
              required runtime and credential paths below, or use a configured
              secret environment profile. Codex can use its native read-only
              mode.
            </p>
          )}
          <details>
            <summary>Reviewer runtime & credential paths</summary>
            <div className="compact-form">
              <label>
                Read-only runtime paths, one per line
                <textarea
                  rows={2}
                  value={state.reviewerRuntimePaths}
                  onChange={(event) =>
                    patch({ reviewerRuntimePaths: event.target.value })
                  }
                  placeholder="Absolute paths on the execution host"
                />
              </label>
              <label>
                Credential paths, one per line
                <textarea
                  rows={2}
                  value={state.reviewerCredentialPaths}
                  onChange={(event) =>
                    patch({ reviewerCredentialPaths: event.target.value })
                  }
                  placeholder="Specific credential files or directories"
                />
              </label>
              <label className="check">
                <input
                  type="checkbox"
                  checked={state.reviewerCredentialWrites}
                  onChange={(event) =>
                    patch({ reviewerCredentialWrites: event.target.checked })
                  }
                />
                Allow credential refresh writes to these paths
              </label>
              <p className="muted small">
                Enter paths, never secret values. Directories expose their
                contained settings too. The server rejects whole-home and root
                mounts. Adding paths requires the Linux filesystem sandbox,
                including for Codex.
              </p>
            </div>
          </details>
          <div className="compact-row">
            <label>
              Verification program
              <input
                value={state.program}
                onChange={(event) => patch({ program: event.target.value })}
                required
                placeholder="just"
              />
            </label>
            <label>
              Verification arguments, one per line
              <textarea
                value={state.args}
                onChange={(event) => patch({ args: event.target.value })}
                rows={2}
                placeholder="verify"
              />
            </label>
          </div>
          <details>
            <summary>Base, models & skills</summary>
            <label>
              Base revision
              <input
                value={state.base}
                onChange={(event) => patch({ base: event.target.value })}
                required
              />
            </label>
            <div className="compact-row">
              <label>
                Worker model
                <input
                  value={state.workerModel}
                  onChange={(event) =>
                    patch({ workerModel: event.target.value })
                  }
                  placeholder="Auto / harness default"
                />
              </label>
              <label>
                Reviewer model
                <input
                  value={state.reviewerModel}
                  onChange={(event) =>
                    patch({ reviewerModel: event.target.value })
                  }
                  placeholder="Auto / harness default"
                />
              </label>
            </div>
            <fieldset className="compact-form">
              <legend>Universal task skills</legend>
              <ErrorText>{skills.error}</ErrorText>
              {skills.loading && <p className="muted small">Loading approved skills…</p>}
              {skills.value?.map((skill) => (
                <label className="check" key={skill.name}>
                  <input
                    type="checkbox"
                    checked={skill.automatic || paths(state.skills || "").includes(skill.name)}
                    disabled={skill.automatic || !connected || !!skills.error}
                    onChange={(event) => {
                      const selected = new Set(paths(state.skills || ""));
                      if (event.target.checked) selected.add(skill.name);
                      else selected.delete(skill.name);
                      patch({ skills: [...selected].join("\n") });
                    }}
                  />
                  <span>{skill.name} · {skill.stages.join(", ")}{skill.automatic ? " (always applied)" : ""}</span>
                </label>
              ))}
              {paths(state.skills || "").filter((name) => skills.value && !skills.value.some((skill) => skill.name === name)).map((name) => (
                <label className="check" key={name}>
                  <input type="checkbox" checked onChange={() => patch({ skills: paths(state.skills || "").filter((item) => item !== name).join("\n") })} />
                  <span>{name} (no longer available; uncheck to remove)</span>
                </label>
              ))}
              <button type="button" disabled={!connected} onClick={skills.refresh}>Refresh skills</button>
              <p className="muted small">The controller freezes approved instructions and hashes for the selected stages. Skills cannot grant tools or bypass verification.</p>
            </fieldset>
          </details>
          <p className="muted small">
            Plan → implement → verify → independent read-only review. Up to 3
            repairs. A ready result stays local until you choose to ship.
          </p>
          <div className="inline-actions">
            <button type="button" onClick={() => patch({ show: false })}>
              Close
            </button>
            <button className="primary" disabled={!connected || !!busy}>
              {busy === "create" ? "Queueing…" : "Start development task"}
            </button>
          </div>
        </form>
      )}
      {local.map((task) => (
        <article className={`development-card task-state-${task.state}`} key={task.id}>
          <header>
            <GoblinPortrait role={taskRole(task.state)} motion={["planning", "implementing", "verifying", "repairing", "reviewing"].includes(task.state) ? "working" : task.state === "ready" ? "celebrate" : ["uncertain", "needs_attention"].includes(task.state) ? "attention" : undefined} />
            <h3>{task.title}</h3>
            <Status value={task.state} />
          </header>
          <div className="task-stages">
            {stages.map((stage) => {
              const step = task.steps
                .filter((step) => step.kind === stage)
                .at(-1);
              return (
                <span
                  key={stage}
                  className={`task-stage ${step?.state || "pending"}`}
                >
                  <span />
                  {stage}
                </span>
              );
            })}
          </div>
          <div className="task-counters">
            <span>{task.repairs_used} repairs used</span>
            {!!task.repair_epoch && <span>Budget {task.repair_epoch + 1}</span>}
            {typeof task.lifetime_repairs === "number" &&
              task.lifetime_repairs > task.repairs_used && (
                <span>{task.lifetime_repairs} repairs total</span>
              )}
            {task.freshness_restarts > 0 && (
              <span>
                {task.freshness_restarts} freshness restart
                {task.freshness_restarts === 1 ? "" : "s"}
              </span>
            )}
            <span>Worktree {task.cleanup}</span>
          </div>
          {(Object.keys(task.routing || {}).length > 0 || Object.keys(task.skill_digests || {}).length > 0) && (
            <details className="task-routing">
              <summary>Routing & frozen skills</summary>
              {Object.entries(task.routing || {}).map(([stage, choice]) => (
                <div className="task-step" key={stage}>
                  <strong>{stage}: {choice.model}{choice.effort ? ` · ${choice.effort}` : ""}</strong>
                  <p>{choice.profile_id} · {choice.wanted === choice.selected ? choice.selected : `${choice.wanted} → ${choice.selected}`}</p>
                  <ul>{choice.notes.map((note, index) => <li key={index}>{note}</li>)}</ul>
                </div>
              ))}
              {Object.entries(task.skill_digests || {}).map(([name, digest]) => (
                <p key={name} className="muted small" title={digest}>{name} · {digest.slice(0, 12)}</p>
              ))}
            </details>
          )}
          <ErrorText>{task.last_error}</ErrorText>
          {task.review && (
            <div className="task-review">
              <strong>
                {task.review.verdict === "approved"
                  ? "Review approved"
                  : "Changes requested"}
              </strong>
              <p>{task.review.summary}</p>
              {task.review.findings.length > 0 && (
                <ul>
                  {task.review.findings.map((finding, index) => (
                    <li key={index}>{finding}</li>
                  ))}
                </ul>
              )}
            </div>
          )}
          {task.state === "ready" && (
            <p className="task-ready">
              Checks and independent review passed. Ready to inspect and ship.
            </p>
          )}
          <details>
            <summary>Steps & plan</summary>
            {task.plan && <pre className="task-plan">{task.plan}</pre>}
            {task.steps.map((step) => (
              <div className="task-step" key={step.id}>
                <div>
                  <strong>{step.kind}</strong>
                  <Status value={step.state} />
                </div>
                {step.summary && <p>{step.summary}</p>}
                {step.chat_id && (
                  <button
                    onClick={() =>
                      openProject(
                        task.worktree_project_id,
                        "chat",
                        step.chat_id!,
                      )
                    }
                  >
                    Open {step.kind} conversation
                  </button>
                )}
              </div>
            ))}
          </details>
          {task.state === "needs_attention" && task.cleanup !== "removed" && (
            <ResumeTask
              task={task}
              viewId={view.view_id}
              refresh={() => {
                tasks.refresh();
                refresh();
              }}
            />
          )}
          <div className="inline-actions task-actions">
            {task.worktree && task.cleanup !== "removed" && (
              <>
                <button
                  onClick={() =>
                    openProject(task.worktree_project_id, "changes")
                  }
                >
                  <Icon name="pull-request" />
                  Changes
                </button>
                <button
                  onClick={() => openProject(task.worktree_project_id, "files")}
                >
                  <Icon name="folder" />
                  Files
                </button>
                {task.gate_id && (
                  <button
                    onClick={() =>
                      openProject(
                        task.worktree_project_id,
                        "verification",
                        task.gate_id!,
                      )
                    }
                  >
                    <Icon name="shield" />
                    Verification
                  </button>
                )}
              </>
            )}
            {!["ready", "cancelled"].includes(task.state) && (
              <button
                className="danger"
                disabled={!connected || !!busy}
                onClick={() => void act(task, "cancel")}
              >
                Cancel task
              </button>
            )}
            {["ready", "cancelled", "needs_attention"].includes(task.state) &&
              task.cleanup !== "removed" && (
                <button
                  disabled={!connected || !!busy}
                  onClick={() => void act(task, "cleanup")}
                >
                  Clean up worktree
                </button>
              )}
          </div>
        </article>
      ))}
      {!local.length && !state.show && !tasks.loading && !tasks.error && (
        <p className="muted empty-note">
          Create a task to plan, build, verify, and review a change in its own
          worktree.
        </p>
      )}
    </section>
  );
}
