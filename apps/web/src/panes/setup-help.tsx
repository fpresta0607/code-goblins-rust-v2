import { useEffect, useRef } from "react";
import { WorkshopBanner, QuestStep } from "../WorkshopUI";
import { useRemote, useWorkspace } from "../workspace-state";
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
  const { api, connected, projects, catalog, resources, refresh } = useWorkspace();
  const coordinator = useRemote("setup:ceo:" + connected, signal => connected ? api.ceo(signal) : Promise.resolve(null), 5000);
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
      <WorkshopBanner id="setup-title" chapter="Chapter 01 · The workshop" title="Help & setup"
        description="Get your workshop ready, one real checkpoint at a time."
        actions={<IconButton icon="close" title="Close help" onClick={dismiss} />} />
      <ol className="setup-steps workshop-quests">
        <QuestStep number={1} icon="warning" title="Connect to the engine"
          state={connected ? "ready" : "next"}
          description={connected ? "Controller connected." : "Open Home from your local Goblins controller. If it is stopped, launch it using your installation guide."}
          actions={<button onClick={refresh}>Retry</button>} />
        <QuestStep number={2} icon="folder" title="Add a project"
          state={!connected ? "locked" : projects.length ? "ready" : "next"}
          description={connected && projects.length ? `${projects.length} registered on this host.` : "Select an existing project on the machine running Goblins."}
          actions={<button disabled={!connected} onClick={() => next(addProject)}>Add</button>} />
        <QuestStep number={3} icon="key" title="Prepare an AI account"
          state={!connected || !projects.length ? "locked" : "next"}
          description={connected && accounts !== undefined ? `${accounts} enabled login profile(s) marked ready. Provider authentication is checked when used.` : "Install and sign in through your chosen coding harness, then configure its login profile."}
          actions={<button disabled={!connected || !projects.length} onClick={() => next(connections)}>Connections</button>} />
        <QuestStep number={4} icon="comment" title="Meet your CEO"
          state={!connected || !projects.length ? "locked" : coordinator.loading || coordinator.error ? "unknown" : coordinator.value ? "ready" : "next"}
          description={connected && !coordinator.error && coordinator.value ? "A coordinator conversation is assigned. Restore it without sending another prompt." : "Create or assign a single coordinator conversation to track your portfolio and ask for human decisions."}
          actions={<button disabled={!connected || !projects.length} onClick={() => next(ceo)}>Set up CEO</button>} />
        <QuestStep number={5} icon="arrange" title="Make a workspace"
          state={!connected || !projects.length ? "locked" : "unknown"}
          description="Open a chat and use + to add a blank tile. Select a terminal, browser, board, or other tool inside it." />
      </ol>
      <section className="setup-lifecycle" aria-label="Working with agents"><h3>How the workshop works</h3><details><summary>Decisions and permissions</summary><p>Use the Command Center for blocking questions, restricted approvals and uncertain work. A Ready task is not published. Annotate evidence and send an explicit decision; comments alone never authorize a tool.</p></details><details><summary>Context, Redis and recovery</summary><p>SQLite owns durable state. Redis is optional and accelerates current-state reads and semantic retrieval when configured. A cache failure falls back to SQLite. Interrupted execution must be reconciled before retrying.</p></details><details><summary>Projects and verification</summary><p>Agents work in separate Git worktrees. Review changes and verification evidence before merging. Closing tiles never cancels a task.</p></details></section>
      <section className="setup-lifecycle" aria-label="App lifecycle">
        <h3>Running Goblins</h3>
        <p>{connected && resources ? `${resources.active_jobs} active and ${resources.queued_jobs} queued jobs on this controller.` : "Live job counts are unavailable."}</p>
        <p>Closing a tab or this browser does not cancel a job. Restart or stop the controller through its own launch/service environment, and reconnect from its printed URL. Do not stop Herdr to restart Home.</p>
        <p>For installation, updates and troubleshooting, follow the runtime package's docs/RUN.md and operations guide. Native install, restart, quit and update controls are not yet provided by this browser build.</p>
      </section>
      <div className="inline-actions"><button className="primary" onClick={dismiss}>Done</button></div>
    </dialog>
  );
}
