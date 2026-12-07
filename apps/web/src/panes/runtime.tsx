import { lazy, Suspense, useEffect, useState } from "react";
import { resourceFreshness } from "../resource-freshness";
import { ApprovalList } from "./connections";
import { TaskBoard } from "./tasks";
const LiveTerminal = lazy(() =>
  import("./live-terminal").then((module) => ({
    default: module.LiveTerminal,
  })),
);
import { bytes, statusLabel, type Session } from "../client";
import { Icon } from "../Icon";
import {
  message,
  uniqueId,
  useRemote,
  useViewState,
  useWorkspace,
} from "../workspace-state";
import {
  Empty,
  ErrorText,
  IconButton,
  Status,
  Toolbar,
  type PaneProps,
} from "./shared";

export function TerminalPane({ view, project, bind }: PaneProps) {
  const { api, sessions, connected, refresh, resources } = useWorkspace();
  const [state, patch] = useViewState(view.view_id, {
    launch_id: uniqueId("session"),
    program: "bash",
    args: "",
    memory: "2",
    cpu: "1",
    hard: false,
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const local = sessions.filter((session) => session.cwd === project.cwd);
  const selected = sessions.find((session) => session.id === view.reference_id);
  const launch = async () => {
    if (!connected || busy) return;
    setBusy(true);
    setError("");
    try {
      const session = await api.start({
        id: state.launch_id,
        cwd: project.cwd,
        argv: [state.program.trim(), ...state.args.split("\n").filter(Boolean)],
        resources: {
          memory_bytes: Math.round(Number(state.memory) * 1024 ** 3),
          cpu_slots: Number(state.cpu),
          disk_bytes: 256 * 1024 ** 2,
          max_processes: 512,
          enforcement: state.hard ? "required" : "admission_only",
        },
        priority: 0,
      });
      bind(
        session.id,
        `${state.program.split("/").at(-1)} · ${session.id.slice(-4)}`,
      );
      refresh();
    } catch (error) {
      setError(message(error));
      refresh();
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="pane terminal-pane" aria-label="Terminal">
      <Toolbar>
        <select
          aria-label="Terminal session"
          value={view.reference_id || ""}
          onChange={(event) =>
            bind(event.target.value, event.target.value || "Terminal")
          }
        >
          <option value="">New terminal</option>
          {local.map((session) => (
            <option key={session.id} value={session.id}>
              {session.id} · {statusLabel(session)}
            </option>
          ))}
        </select>
        <span className="toolbar-spacer" />
        {selected && <Status value={selected.launch_state} />}
      </Toolbar>
      {selected ? (
        <TerminalSession session={selected} viewId={view.view_id} />
      ) : view.reference_id ? (
        <Empty icon="terminal" title="Waiting for session">
          <p>{view.reference_id}</p>
        </Empty>
      ) : (
        <form
          className="terminal-launch"
          onSubmit={(event) => {
            event.preventDefault();
            void launch();
          }}
        >
          <div className="terminal-launch-heading">
            <Icon name="terminal" />
            <span>
              Run in <strong>{project.name}</strong>
            </span>
          </div>
          <div className="compact-row">
            <label>
              Program
              <input
                value={state.program}
                onChange={(event) => patch({ program: event.target.value })}
                placeholder="bash"
                required
              />
            </label>
            <button className="primary" disabled={!connected || busy}>
              {busy ? "Queueing…" : "Start terminal"}
            </button>
          </div>
          <details>
            <summary>Arguments & resources</summary>
            <label>
              Arguments, one per line
              <textarea
                rows={2}
                value={state.args}
                onChange={(event) => patch({ args: event.target.value })}
              />
            </label>
            <div className="compact-row">
              <label>
                RAM reservation (GiB)
                <input
                  type="number"
                  min="0.125"
                  step="0.125"
                  value={state.memory}
                  onChange={(event) => patch({ memory: event.target.value })}
                />
              </label>
              <label>
                CPU slots
                <input
                  type="number"
                  min="1"
                  step="1"
                  value={state.cpu}
                  onChange={(event) => patch({ cpu: event.target.value })}
                />
              </label>
            </div>
            <label className="check">
              <input
                type="checkbox"
                checked={state.hard}
                disabled={!resources?.enforcement.available}
                onChange={(event) => patch({ hard: event.target.checked })}
              />
              Require OS resource limits
            </label>
          </details>
          <ErrorText>{error}</ErrorText>
        </form>
      )}
    </section>
  );
}

function TerminalSession({
  session,
  viewId,
}: {
  session: Session;
  viewId: string;
}) {
  const { api, connected, refresh, notify, operation, completeOperation } =
    useWorkspace();
  const [state, patch] = useViewState(`${viewId}:terminal-input`, {
    input: "",
  });
  const [snapshot, setSnapshot] = useState(false);
  const live =
    session.launch_state === "running" && !!session.address && !snapshot;
  const read = useRemote(
    `terminal:${session.id}:${session.address}:${live}`,
    (signal) =>
      session.address && !live
        ? api.read(session.id, signal)
        : Promise.resolve(null),
    !live && session.launch_state === "running" ? 2500 : 0,
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const unresolved = session.unresolved_operations || [];
  const active =
    session.launch_state === "running" &&
    !!session.address &&
    !unresolved.length;
  const action = async (kind: "send" | "interrupt" | "kill") => {
    if (!connected || busy) return;
    if (
      kind === "kill" &&
      !window.confirm(
        session.launch_state === "queued"
          ? "Remove this session from the queue?"
          : "End this session? Its files will remain.",
      )
    )
      return;
    setBusy(true);
    setError("");
    const scope = `session:${session.id}:${kind}`;
    const input = kind === "send" ? state.input : undefined;
    try {
      await api.action(session.id, kind, operation(scope, { input }), input);
      completeOperation(scope);
      if (kind === "send") patch({ input: "" });
      refresh();
      read.refresh();
    } catch (error) {
      setError(message(error));
      refresh();
    } finally {
      setBusy(false);
    }
  };
  const acknowledge = async (id: string) => {
    if (
      !window.confirm(
        "Have you inspected this session? This accepts the action's unknown outcome. It will not repeat the action, assert that it succeeded, or release its resource reservation.",
      )
    )
      return;
    setBusy(true);
    setError("");
    try {
      await api.acknowledge(
        session.id,
        id,
        "Inspected from Goblins Home; accepted unknown outcome",
      );
      notify(
        "Acknowledgment recorded. The original action remains non-replayable.",
      );
      refresh();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="terminal-session">
      {!live && (
        <div className="terminal-observation">
          <span>Text snapshot</span>
          <span className="toolbar-spacer" />
          {session.launch_state === "running" && (
            <button onClick={() => setSnapshot(false)}>
              Attach live terminal
            </button>
          )}
          <IconButton
            icon="refresh"
            title="Refresh terminal output"
            disabled={!session.address || !connected}
            onClick={read.refresh}
          />
        </div>
      )}
      {session.queue_reasons.map((reason, index) => (
        <p className="callout" key={index}>
          {reason.message}
        </p>
      ))}
      {unresolved.map((pending) => (
        <div className="callout" role="alert" key={pending.operation_id}>
          <strong>{pending.kind}: uncertain outcome</strong>
          <p>Inspect the output before continuing.</p>
          <code>{pending.operation_id}</code>
          <button
            disabled={busy || !connected}
            onClick={() => void acknowledge(pending.operation_id)}
          >
            Acknowledge after inspection
          </button>
        </div>
      ))}
      {live ? (
        <Suspense
          fallback={<p className="muted empty-note">Opening terminal…</p>}
        >
          <LiveTerminal
            id={session.id}
            observe={!!unresolved.length}
            snapshot={() => setSnapshot(true)}
          />
        </Suspense>
      ) : (
        <pre className="terminal-output">
          {read.value?.text ||
            (session.address ? "No output captured yet." : "Waiting to start…")}
        </pre>
      )}
      <ErrorText>{error || read.error || session.last_error}</ErrorText>
      <div className="terminal-input">
        {!live && (
          <textarea
            aria-label="Terminal input"
            value={state.input}
            onChange={(event) => patch({ input: event.target.value })}
            placeholder="Paste input and submit to this session"
            rows={2}
            disabled={!active || busy || !connected}
          />
        )}
        <div className="terminal-controls">
          {!live && (
            <button
              className="primary"
              disabled={!active || busy || !connected || !state.input.trim()}
              onClick={() => void action("send")}
            >
              Send input
            </button>
          )}
          <button
            disabled={!active || busy || !connected}
            onClick={() => void action("interrupt")}
          >
            Interrupt
          </button>
          <span className="toolbar-spacer" />
          <button
            className="danger"
            disabled={
              busy ||
              !connected ||
              ["finished", "cancelled"].includes(session.launch_state)
            }
            onClick={() => void action("kill")}
          >
            {session.launch_state === "queued"
              ? "Cancel queued job"
              : "End session"}
          </button>
        </div>
      </div>
    </div>
  );
}

export function ResourcesPane() {
  const { resources, connected } = useWorkspace();
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  if (!resources)
    return <Empty icon="drive" title="Waiting for measurements" />;
  const { snapshot, budget } = resources;
  const freshness = resourceFreshness(snapshot.measured_at_ms, now, connected);
  const freshnessLabel = { recent: "Recent local measurement", stale: "Stale measurement", disconnected: "Disconnected · last known reading", unknown: "Measurement time unknown" }[freshness.state];
  const percent = budget.memory_budget_bytes
    ? Math.min(
        100,
        (budget.memory_reserved_bytes / budget.memory_budget_bytes) * 100,
      )
    : 0;
  return (
    <section className="pane scroll-pane resource-pane" aria-label="Resources">
      <p className="muted small" role="status">{freshnessLabel}{freshness.ageSeconds === null ? "" : ` · ${freshness.ageSeconds}s ago`}</p>
      <div className="resource-total">
        <span>Job memory reservations</span>
        <strong>
          {bytes(budget.memory_reserved_bytes)}{" "}
          <small>/ {bytes(budget.memory_budget_bytes)}</small>
        </strong>
        <div
          className="meter"
          role="meter"
          aria-label="Memory reservation"
          aria-valuenow={Math.round(percent)}
          aria-valuemin={0}
          aria-valuemax={100}
        >
          <span style={{ width: `${percent}%` }} />
        </div>
      </div>
      <dl className="resource-metrics">
        <div>
          <dt>Available RAM</dt>
          <dd>{bytes(snapshot.available_memory_bytes)}</dd>
        </div>
        <div>
          <dt>Host reserve</dt>
          <dd>{bytes(budget.host_memory_reserve_bytes)}</dd>
        </div>
        <div>
          <dt>CPU slots reserved</dt>
          <dd>
            {budget.cpu_slots_reserved} / {budget.cpu_slot_budget ?? "Unknown"}
          </dd>
        </div>
        <div>
          <dt>CPU activity</dt>
          <dd>
            {snapshot.cpu_usage_percent == null
              ? "Measuring…"
              : `${snapshot.cpu_usage_percent.toFixed(0)}%`}
          </dd>
        </div>
        <div>
          <dt>Available runtime disk</dt>
          <dd>{bytes(snapshot.disk_available_bytes)}</dd>
        </div>
        <div>
          <dt>Active jobs</dt>
          <dd>
            {resources.active_jobs} / {resources.policy.max_concurrent_jobs}
          </dd>
        </div>
        <div>
          <dt>Queued jobs</dt>
          <dd>{resources.queued_jobs}</dd>
        </div>
      </dl>
      <p className="muted small">
        Reservations estimate capacity; they are not measured use. Scope:{" "}
        {snapshot.measurement_scope.replaceAll("_", " ")}.
      </p>
      <p className="muted small">
        {resources.enforcement.available
          ? "OS resource limits are available for jobs that require them."
          : resources.enforcement.reason ||
            "OS resource limits are unavailable."}
      </p>
    </section>
  );
}

export function BoardPane({ view, project, bind }: PaneProps) {
  const { api, sessions, workflows, connected, refresh, open } = useWorkspace();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  const [showSubmit, setShowSubmit] = useState(false);
  const [workflowId, setWorkflowId] = useState(() => uniqueId("workflow"));
  const [spec, setSpec] = useState("");
  const local = sessions.filter((session) => session.cwd === project.cwd);
  const graphs = workflows;
  const workflowAction = async (
    id: string,
    action: "approve" | "cancel",
    node?: string,
  ) => {
    if (
      action === "cancel" &&
      !window.confirm("Cancel this workflow and its unfinished sessions?")
    )
      return;
    setBusy(id);
    setError("");
    try {
      await api.workflowAction(id, action, node);
      refresh();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  const submit = async () => {
    setBusy("submit");
    setError("");
    try {
      await api.submitWorkflow(workflowId, JSON.parse(spec));
      setShowSubmit(false);
      setWorkflowId(uniqueId("workflow"));
      refresh();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  return (
    <section className="pane board-pane" aria-label="Board">
      <Toolbar>
        <span>{local.length} sessions</span>
        <span className="toolbar-spacer" />
        <button onClick={() => setShowSubmit((old) => !old)}>
          <Icon name="plus" />
          Workflow
        </button>
        <IconButton icon="refresh" title="Refresh board" onClick={refresh} />
      </Toolbar>
      <ErrorText>{error}</ErrorText>
      {showSubmit && (
        <form
          className="compact-form"
          onSubmit={(event) => {
            event.preventDefault();
            void submit();
          }}
        >
          <label>
            Workflow ID
            <input
              value={workflowId}
              onChange={(event) => setWorkflowId(event.target.value)}
              required
            />
          </label>
          <label>
            Workflow graph JSON
            <textarea
              value={spec}
              onChange={(event) => setSpec(event.target.value)}
              rows={8}
              placeholder={'{"title":"Project work","nodes":[…]}'}
              required
            />
          </label>
          <button className="primary" disabled={!connected || !!busy}>
            Validate and submit
          </button>
        </form>
      )}
      <div className="board-content">
        <TaskBoard view={view} project={project} bind={bind} />
        <h3 className="section-heading">Sessions</h3>
        <div className="board-columns">
          {[
            { title: "Queued", states: ["queued", "prepared"] },
            {
              title: "Active",
              states: ["launching", "running", "uncertain", "cleanup_pending"],
            },
            { title: "Finished", states: ["finished", "cancelled"] },
          ].map((column) => (
            <section className="board-column" key={column.title}>
              <h3>
                {column.title}
                <span>
                  {
                    local.filter((session) =>
                      column.states.includes(session.launch_state),
                    ).length
                  }
                </span>
              </h3>
              {local
                .filter((session) =>
                  column.states.includes(session.launch_state),
                )
                .map((session) => (
                  <button
                    className="task-card"
                    key={session.id}
                    onClick={() => open("terminal", session.id)}
                  >
                    <strong>{session.id}</strong>
                    <Status value={session.launch_state} />
                    {session.queue_reasons.map((reason) => (
                      <p key={reason.code}>{reason.message}</p>
                    ))}
                    {session.unresolved_operations?.length ? (
                      <p className="attention">Action needs inspection</p>
                    ) : null}
                    <span className="muted small">
                      Verification: {session.verification.replaceAll("_", " ")}
                    </span>
                  </button>
                ))}
            </section>
          ))}
        </div>
        <ApprovalList projectId={project.id} />
        {graphs.length > 0 && (
          <h3 className="section-heading">Workflows · all projects</h3>
        )}
        {graphs.map((workflow) => (
          <article className="workflow-card" key={workflow.id}>
            <header>
              <h3>{workflow.title || workflow.id}</h3>
              <Status value={workflow.state} />
            </header>
            {workflow.nodes.map((node) => (
              <div className="workflow-node" key={node.id}>
                <div>
                  <strong>{node.id}</strong>
                  <Status value={node.state} />
                </div>
                {node.depends_on.length > 0 && (
                  <p className="muted small">
                    After {node.depends_on.join(", ")}
                  </p>
                )}
                {node.approval_message && <p>{node.approval_message}</p>}
                <ErrorText>{node.last_error}</ErrorText>
                <div className="inline-actions">
                  {node.session_id && (
                    <button onClick={() => open("terminal", node.session_id!)}>
                      Inspect session
                    </button>
                  )}
                  {node.state === "awaiting_approval" && (
                    <button
                      className="primary"
                      disabled={!connected || busy === workflow.id}
                      onClick={() =>
                        void workflowAction(workflow.id, "approve", node.id)
                      }
                    >
                      Approve
                    </button>
                  )}
                </div>
              </div>
            ))}
            {!["succeeded", "cancelled", "failed"].includes(workflow.state) && (
              <button
                className="danger"
                disabled={!connected || !!busy}
                onClick={() => void workflowAction(workflow.id, "cancel")}
              >
                Cancel workflow
              </button>
            )}
          </article>
        ))}
      </div>
    </section>
  );
}
