import { useEffect, useState } from "react";
import { ImageReview } from "./image-review";
import {
  completeDelivery,
  deliveryOperation,
  readDelivery,
  releaseRejectedDelivery,
} from "../delivery-journal";
import { GitDelivery } from "./delivery";
import { Icon } from "../Icon";
import type { RepositorySearch, RepositorySnapshot, Ship } from "../workspace-api";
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

const isReviewImage = (path: string) => /\.(png|jpe?g)$/i.test(path);

export function FilesPane({ view, project }: PaneProps) {
  const { api, open } = useWorkspace();
  const [state, patch] = useViewState(view.view_id, { path: "", filter: "" });
  const files = useRemote(`files:${project.id}`, (signal) =>
    api.files(project.id, "", signal),
  );
  const raster = isReviewImage(state.path);
  const file = useRemote(`file:${project.id}:${state.path}`, (signal) =>
    state.path && !raster
      ? api.file(project.id, state.path, signal)
      : Promise.resolve(null),
  );
  return (
    <section className="pane files-pane" aria-label="Files">
      <Toolbar>
        <input
          aria-label="Filter files"
          placeholder="Filter files…"
          value={state.filter}
          onChange={(event) => patch({ filter: event.target.value })}
        />
        <IconButton
          icon="refresh"
          title="Refresh files"
          onClick={() => {
            files.refresh();
            file.refresh();
          }}
        />
      </Toolbar>
      <ErrorText>{files.error || file.error}</ErrorText>
      <div className="file-workspace">
        <nav className="file-list" aria-label="Project files">
          {files.value?.files
            .filter((file) =>
              file.path.toLowerCase().includes(state.filter.toLowerCase()),
            )
            .map((file) => (
              <button
                key={file.path}
                className={state.path === file.path ? "selected" : ""}
                title={file.path}
                onClick={() => patch({ path: file.path })}
              >
                <Icon name="file" />
                <span>{file.path}</span>
              </button>
            ))}
          {files.value?.truncated && (
            <p className="muted small">
              The file list was limited by the server.
            </p>
          )}
        </nav>
        <div className="file-reader">
          {raster ? <>
            <div className="file-title"><span title={state.path}>{state.path}</span><button type="button" onClick={() => open("review", state.path)}>Open in Review</button></div>
            <ImageReview key={project.id+":"+state.path} projectId={project.id} path={state.path} />
          </> : file.value && file.value.path === state.path ? (
            <>
              <div className="file-title">
                <span title={file.value.path}>{file.value.path}</span>
                <span className="muted small">Read only</span>
              </div>
              <pre className="source-view">
                <code>{file.value.content}</code>
              </pre>
            </>
          ) : (
            <Empty
              icon="file"
              title={
                file.loading && state.path ? "Opening file…" : "Select a file"
              }
            />
          )}
        </div>
      </div>
    </section>
  );
}

export function ReviewPane({ view, project, bind }: PaneProps) {
  const { api, connected } = useWorkspace();
  const [state, patch] = useViewState(view.view_id, { filter: "" });
  const files = useRemote(`review-files:${project.id}`, (signal) => api.files(project.id, "", signal));
  const path = view.reference_id || "";
  const images = (files.value?.files || []).filter(file => isReviewImage(file.path));
  const filtered = images.filter(file => file.path.toLowerCase().includes(state.filter.toLowerCase()));
  return <section className="pane files-pane" aria-label="Review">
    <Toolbar>
      <input aria-label="Filter review images" placeholder="Filter images…" value={state.filter} onChange={event => patch({ filter: event.target.value })} />
      <IconButton icon="refresh" title="Refresh review images" onClick={files.refresh} />
    </Toolbar>
    <ErrorText>{files.error}</ErrorText>
    <div className="file-workspace">
      <nav className="file-list" aria-label="Review images">
        {filtered.map(file => <button type="button" key={file.path} className={path === file.path ? "selected" : ""} title={file.path} onClick={() => bind(file.path)}><Icon name="images" /><span>{file.path}</span></button>)}
        {connected && !files.loading && !files.error && !filtered.length && <p className="muted small">No matching project images.</p>}
        {files.value?.truncated && <p className="muted small">The file list was limited by the server.</p>}
      </nav>
      <div className="file-reader">
        {isReviewImage(path) ? <ImageReview key={`${project.id}:${path}`} projectId={project.id} path={path} /> : <Empty icon="images" title="Select a project image"><p>Choose a PNG or JPEG to annotate and save to project context.</p></Empty>}
      </div>
    </div>
  </section>;
}

export function ChangesPane({ project }: PaneProps) {
  const { api, open } = useWorkspace();
  const changes = useRemote(
    `changes:${project.id}`,
    (signal) => api.changes(project.id, signal),
    5000,
  );
  return (
    <section className="pane changes-pane" aria-label="Changes">
      <Toolbar>
        <Icon name="pull-request" />
        <span>{changes.value?.branch || "Detached HEAD"}</span>
        <span className="toolbar-spacer" />
        <button onClick={() => open("verification")}>
          <Icon name="shield" />
          Verify
        </button>
        <IconButton
          icon="refresh"
          title="Refresh changes"
          onClick={changes.refresh}
        />
      </Toolbar>
      <ErrorText>{changes.error}</ErrorText>
      {changes.value ? (
        <div className="diff-content">
          <pre className="git-summary">
            {changes.value.summary || "Working tree is clean."}
          </pre>
          {changes.value.diff ? (
            <pre className="diff-view">
              {changes.value.diff.split("\n").map((line, index) => (
                <span
                  key={index}
                  className={
                    line.startsWith("+")
                      ? "added"
                      : line.startsWith("-")
                        ? "removed"
                        : line.startsWith("@@")
                          ? "hunk"
                          : ""
                  }
                >
                  {line || " "}
                  {"\n"}
                </span>
              ))}
            </pre>
          ) : (
            <p className="muted empty-note">No tracked diff.</p>
          )}
          {changes.value.truncated && (
            <p className="callout">
              The diff was truncated. Inspect the full change in your project
              before shipping.
            </p>
          )}
        </div>
      ) : (
        <Empty icon="pull-request" title="Reading changes…" />
      )}
    </section>
  );
}

function RepositoryIndex({ projectId }: { projectId: string }) {
  const { api, connected } = useWorkspace();
  const [query, setQuery] = useState("");
  const [snapshot, setSnapshot] = useState<RepositorySnapshot | null>(null);
  const [result, setResult] = useState<RepositorySearch | null>(null);
  const [semantic, setSemantic] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const run = async (action: "refresh" | "search" | "clear" | "semantic") => {
    if (busy || !connected) return;
    setBusy(true);
    setError("");
    setResult(null);
    setSnapshot(null);
    try {
      if (action !== "search") setSemantic("");
      if (action === "semantic") {
        const index = await api.refreshSemanticIndex(projectId);
        setSemantic(index.chunks + " semantic chunks · " + index.dimension + " dimensions · " + index.model + " · " + index.head.slice(0,12));
      } else if (action === "refresh") {
        setSnapshot(await api.refreshRepositoryIndex(projectId));
      } else if (action === "clear") {
        await api.clearRepositoryIndex(projectId);
      } else {
        const next = await api.searchRepositoryIndex(projectId, query.trim());
        setSnapshot(next.snapshot);
        setResult(next);
      }
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };
  return <details className="repository-index">
    <summary>Repository search (local)</summary>
    <p className="muted">Opt in to index committed source text in the local controller. Review your tracked files for secrets first. Uncommitted changes are not indexed.</p>
    <div className="repository-index-actions">
      <button type="button" disabled={!connected || busy} onClick={() => void run("refresh")}>Refresh index</button>
      <button type="button" disabled={!connected || busy} onClick={() => void run("semantic")}>Build Redis semantic index</button>
      <button type="button" disabled={!connected || busy} onClick={() => void run("clear")}>Clear index</button>
    </div>
    <p className="muted small">Semantic indexing requires an explicitly configured local embedding model and Redis 8; keyword search remains available without them.</p>
    {connected && semantic && <p role="status">{semantic}</p>}
    <form className="repository-index-actions" onSubmit={event => { event.preventDefault(); if (query.trim()) void run("search"); }}>
      <input aria-label="Search committed source" placeholder="Find code or documentation…" value={query} onChange={event => { setQuery(event.target.value); setResult(null); }} maxLength={512}/>
      <button disabled={!connected || busy || !query.trim()}>Search</button>
    </form>
    {!connected ? <p className="muted">Reconnect to search. Previous results are hidden offline.</p> : <>
      <ErrorText>{error}</ErrorText>
      {busy && <p role="status">Working…</p>}
      {snapshot && <p className="muted">Last observed snapshot {snapshot.head.slice(0, 12)} · {snapshot.indexed_files} files · {snapshot.skipped_files} skipped</p>}
      {result && !result.snapshot && <p>No index. Refresh to enable local retrieval.</p>}
      {result?.stale && <p className="callout">HEAD changed. Refresh the index before using results.</p>}
      {result?.snapshot && !result.stale && result.hits.length === 0 && <p>No matching indexed source.</p>}
      {result?.hits.map((hit,index) => <article key={hit.path + ":" + index} className="repository-hit"><strong>{hit.path}</strong><pre>{hit.excerpt}</pre></article>)}
    </>}
  </details>;
}

export function ContextPane({ view, project }: PaneProps) {
  const { api, notify } = useWorkspace();
  const entries = useRemote(`context:${project.id}`, (signal) =>
    api.context(project.id, signal),
  );
  const [state, patch] = useViewState(view.view_id, {
    entry: uniqueId("context"),
    title: "",
    body: "",
    updated: undefined as number | undefined,
    query: "",
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const save = async () => {
    setBusy(true);
    setError("");
    try {
      await api.saveContext(project.id, {
        id: state.entry,
        title: state.title,
        body: state.body,
        ...(state.updated === undefined
          ? {}
          : { expected_updated_at_ms: state.updated }),
      });
      const latest = await api.context(project.id);
      const entry = latest.find((entry) => entry.id === state.entry);
      patch({ updated: entry?.updated_at_ms });
      entries.refresh();
      notify("Project context saved.");
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="pane context-pane" aria-label="Context">
      <Toolbar>
        <input
          aria-label="Filter context"
          placeholder="Find project context…"
          value={state.query}
          onChange={(event) => patch({ query: event.target.value })}
        />
        <IconButton
          icon="plus"
          title="New context entry"
          onClick={() =>
            patch({
              entry: uniqueId("context"),
              title: "",
              body: "",
              updated: undefined,
            })
          }
        />
        <IconButton
          icon="refresh"
          title="Refresh context"
          onClick={entries.refresh}
        />
      </Toolbar>
      <ErrorText>{entries.error || error}</ErrorText>
      <RepositoryIndex key={project.id} projectId={project.id} />
      <div className="context-workspace">
        <nav className="context-list" aria-label="Context entries">
          {entries.value
            ?.filter((entry) =>
              `${entry.title}\n${entry.body}`
                .toLowerCase()
                .includes(state.query.toLowerCase()),
            )
            .map((entry) => (
              <button
                key={entry.id}
                className={state.entry === entry.id ? "selected" : ""}
                onClick={() =>
                  patch({
                    entry: entry.id,
                    title: entry.title,
                    body: entry.body,
                    updated: entry.updated_at_ms,
                  })
                }
              >
                <Icon name="file" />
                <span>{entry.title}</span>
              </button>
            ))}
        </nav>
        <form
          className="context-editor"
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <label>
            Title
            <input
              value={state.title}
              onChange={(event) => patch({ title: event.target.value })}
              placeholder="Project conventions"
              required
            />
          </label>
          <label className="growing-field">
            Context
            <textarea
              value={state.body}
              onChange={(event) => patch({ body: event.target.value })}
              placeholder="Instructions, decisions, and useful project knowledge…"
              required
            />
          </label>
          <button className="primary" disabled={busy}>
            {busy ? "Saving…" : "Save context"}
          </button>
        </form>
      </div>
    </section>
  );
}

export function VerificationPane({ view, project }: PaneProps) {
  const { api, connected, refresh, open } = useWorkspace();
  const gates = useRemote(
    `gates:${project.id}`,
    (signal) => api.gates(project.id, signal),
    2500,
  );
  const [state, patch] = useViewState(view.view_id, {
    id: uniqueId("gate"),
    program: "",
    args: "",
    title: "",
    body: "",
    result: null as Ship | null,
  });
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [shipping, setShipping] = useState("");
  const result = state.result;
  useEffect(() => {
    let cancelled = false;
    const id = readDelivery(project.id).ship?.id;
    if (id)
      void api
        .shipStatus(project.id, id)
        .then((result) => {
          if (!cancelled) {
            patch({ result });
            if (result.state === "created")
              completeDelivery(project.id, "ship", result.operation_id);
          }
        })
        .catch((error) => {
          if (!cancelled) setError(`Saved publication: ${message(error)}`);
        });
    return () => {
      cancelled = true;
    };
  }, [api, project.id, view.view_id]);
  const run = async (argv?: string[]) => {
    setBusy("gate");
    setError("");
    try {
      await api.runGate(project.id, {
        id: state.id,
        argv: argv || [
          state.program.trim(),
          ...state.args.split("\n").filter(Boolean),
        ],
      });
      patch({ id: uniqueId("gate") });
      gates.refresh();
      refresh();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  const ship = async () => {
    if (
      !window.confirm(
        `Push the verified branch for ${project.name} and create a draft pull request? The server will recheck freshness and HEAD before publishing.`,
      )
    )
      return;
    setBusy("ship");
    setError("");
    const body = {
      gate_id: shipping,
      title: state.title,
      body: state.body,
      draft: true as const,
    };
    try {
      const result = await api.ship(project.id, {
        ...body,
        operation_id: await deliveryOperation(project.id, "ship", body),
      });
      patch({ result });
      if (result.state === "created")
        completeDelivery(project.id, "ship", result.operation_id);
      setShipping("");
    } catch (error) {
      await releaseRejectedDelivery(project.id, "ship", error, (id) =>
        api.shipStatus(project.id, id),
      );
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  return (
    <section className="pane verification-pane" aria-label="Verification">
      <Toolbar>
        <span>Freshness-bound checks</span>
        <span className="toolbar-spacer" />
        <IconButton
          icon="refresh"
          title="Refresh verification"
          onClick={gates.refresh}
        />
      </Toolbar>
      <div className="scroll-pane">
        <form
          className="compact-form gate-form"
          onSubmit={(event) => {
            event.preventDefault();
            void run();
          }}
        >
          <label>
            Check program
            <input
              placeholder="cargo, npm, just…"
              value={state.program}
              onChange={(event) => patch({ program: event.target.value })}
              required
            />
          </label>
          <label>
            Arguments, one per line
            <textarea
              rows={2}
              placeholder="test"
              value={state.args}
              onChange={(event) => patch({ args: event.target.value })}
            />
          </label>
          <button className="primary" disabled={!connected || !!busy}>
            <Icon name="shield" />
            {busy === "gate" ? "Queueing check…" : "Run verification"}
          </button>
        </form>
        <ErrorText>{error || gates.error}</ErrorText>
        {gates.value?.map((gate) => (
          <article className="gate-card" key={gate.id}>
            <header>
              <code>
                {Array.isArray(gate.command)
                  ? gate.command.join(" ")
                  : String(gate.command)}
              </code>
              <Status value={gate.status} />
            </header>
            <p className="muted small">
              {gate.head
                ? `HEAD ${gate.head.slice(0, 10)}`
                : "No commit recorded"}
            </p>
            <ErrorText>{gate.error}</ErrorText>
            <div className="inline-actions">
              <button onClick={() => open("terminal", gate.session_id)}>
                Inspect output
              </button>
              {gate.status === "passed" && (
                <button
                  disabled={result?.gate_id === gate.id}
                  onClick={() => setShipping(gate.id)}
                >
                  <Icon name="pull-request" />
                  Create draft PR
                </button>
              )}
            </div>
          </article>
        ))}
        {shipping && (
          <form
            className="compact-form ship-form"
            onSubmit={(event) => {
              event.preventDefault();
              void ship();
            }}
          >
            <h3>Create draft pull request</h3>
            <label>
              Title
              <input
                value={state.title}
                onChange={(event) => patch({ title: event.target.value })}
                required
              />
            </label>
            <label>
              Description
              <textarea
                rows={4}
                value={state.body}
                onChange={(event) => patch({ body: event.target.value })}
              />
            </label>
            <p className="muted small">
              Uses the selected verification receipt and pushes the current
              branch.
            </p>
            <div className="inline-actions">
              <button type="button" onClick={() => setShipping("")}>
                Cancel
              </button>
              <button className="primary" disabled={!connected || !!busy}>
                Push and create draft PR
              </button>
            </div>
          </form>
        )}
        {result != null && (
          <div className="operation-result">
            <div className="result-title">
              <h3>Draft pull request</h3>
              <Status value={result.state} />
            </div>
            <ErrorText>{result.error}</ErrorText>
            {result.url && /^https?:\/\//.test(result.url) && (
              <a href={result.url} target="_blank" rel="noopener noreferrer">
                Open draft pull request
              </a>
            )}
            {result.state === "uncertain" && (
              <p className="callout">
                The outcome is unknown. Inspect the remote repository before
                taking another ship action.
              </p>
            )}
            {result.state === "pending" && (
              <p className="muted small">The publication request is pending.</p>
            )}
            {result.state !== "created" && (
              <button
                disabled={!!busy || !connected}
                onClick={async () => {
                  setBusy("status");
                  try {
                    patch({
                      result: await api.shipStatus(
                        project.id,
                        result.operation_id,
                      ),
                    });
                  } catch (error) {
                    setError(message(error));
                  } finally {
                    setBusy("");
                  }
                }}
              >
                Refresh publication result
              </button>
            )}
          </div>
        )}
        <GitDelivery
          viewId={view.view_id}
          project={project}
          gates={gates.value || []}
          ship={result}
          verify={(argv) => {
            patch({ program: argv[0] || "", args: argv.slice(1).join("\n") });
            void run(argv);
          }}
        />
        {!gates.value?.length && !gates.loading && (
          <p className="muted empty-note">
            No verification receipts for this project.
          </p>
        )}
      </div>
    </section>
  );
}
