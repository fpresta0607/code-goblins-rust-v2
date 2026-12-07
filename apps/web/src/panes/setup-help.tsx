import { useEffect, useRef } from "react";
import { GoblinPortrait } from "../GoblinArt";
import { Icon } from "../Icon";
import { useWorkspace } from "../workspace-state";
import { IconButton } from "./shared";

/** Also available with no registered project. This web client cannot manage
 * its own host process; native lifecycle controls must come from the shell. */
export function SetupHelp({ close, addProject, connections, ceo }: {
  close: () => void;
  addProject: () => void;
  connections: () => void;
  ceo: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const { connected, projects, catalog, resources, refresh } = useWorkspace();
  const accounts = catalog?.document.auth_profiles.filter((item) => item.enabled && item.readiness === "declared_ready").length;
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => { if (element?.open) element.close(); };
  }, []);
  const dismiss = () => { dialog.current?.close(); close(); };
  const next = (action: () => void) => { dismiss(); action(); };
  return (
    <dialog ref={dialog} className="project-dialog setup-dialog" aria-labelledby="setup-title"
      onCancel={(event) => { event.preventDefault(); dismiss(); }}>
      <header><div className="setup-title"><GoblinPortrait role="ceo" /><div><h2 id="setup-title">Help &amp; setup</h2><p className="muted small">Get your workshop ready.</p></div></div><IconButton icon="close" title="Close help" onClick={dismiss} /></header>
      <ol className="setup-steps">
        <li><Icon name={connected ? "check" : "warning"} /><div><strong>Connect to the engine</strong><p>{connected ? "Controller connected." : "Open Home from your local Goblins controller. If it is stopped, launch it using your installation guide."}</p></div><button onClick={refresh}>Retry</button></li>
        <li><Icon name={projects.length ? "check" : "folder"} /><div><strong>Add a project</strong><p>{projects.length ? `${projects.length} registered on this host.` : "Select an existing project on the machine running Goblins."}</p></div><button disabled={!connected} onClick={() => next(addProject)}>Add</button></li>
        <li><Icon name={connected && accounts ? "check" : "key"} /><div><strong>Prepare an AI account</strong><p>{connected && accounts !== undefined ? `${accounts} enabled login profile(s) marked ready. Provider authentication is checked when used.` : "Install and sign in through your chosen coding harness, then configure its login profile."}</p></div><button disabled={!connected || !projects.length} onClick={() => next(connections)}>Connections</button></li>
        <li><Icon name="comment" /><div><strong>Meet your CEO</strong><p>Create or assign a single coordinator conversation. It opens again on startup, tracks the portfolio and asks only for human decisions.</p></div><button disabled={!connected || !projects.length} onClick={() => next(ceo)}>Set up CEO</button></li>
        <li><Icon name="arrange" /><div><strong>Make a workspace</strong><p>Open a chat and use + to add a blank tile. Select a terminal, browser, board, or other tool inside it.</p></div></li>
      </ol>
      <section className="setup-lifecycle" aria-label="Working with agents"><h3>How the workshop works</h3><details><summary>Decisions and permissions</summary><p>Use the Command Center for blocking questions, restricted approvals and uncertain work. A Ready task is not published. Annotate evidence and send an explicit decision; comments alone never authorize a tool.</p></details><details><summary>Context, Redis and recovery</summary><p>SQLite owns durable state. Redis is optional and accelerates current-state reads and semantic retrieval when configured. A cache failure falls back to SQLite. Interrupted execution must be reconciled before retrying.</p></details><details><summary>Projects and verification</summary><p>Agents work in separate Git worktrees. Review changes and verification evidence before merging. Closing tiles never cancels a task.</p></details></section>
      <section className="setup-lifecycle" aria-label="App lifecycle">
        <h3>Running Goblins</h3>
        <p>{connected && resources ? `${resources.active_jobs} active and ${resources.queued_jobs} queued jobs on this controller.` : "Live job counts are unavailable."}</p>
        <p>Closing a tab or this browser does not cancel a job. Restart or stop the controller through its own launch/service environment, and reconnect from its printed URL. Do not stop Herdr to restart Home.</p>
        <p>For installation, updates and troubleshooting, follow the runtime package's RUN.md and operations guide. Native install, restart, quit and update controls are not yet provided by this browser build.</p>
      </section>
      <div className="inline-actions"><button className="primary" onClick={dismiss}>Done</button></div>
    </dialog>
  );
}
