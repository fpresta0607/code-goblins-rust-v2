import { useEffect, useRef, useState } from "react";
import { WorkshopBanner, QuestStep } from "../WorkshopUI";
import { useRemote, useWorkspace } from "../workspace-state";
import { IconButton } from "./shared";

type HostPlatform = "windows" | "linux" | "macos";
const guides: Record<HostPlatform, {label: string; steps: string[]}> = {
  windows: {label:"Windows · WSL2", steps:[
    "In Windows PowerShell, run wsl --list --verbose. If WSL is absent, follow the official Microsoft installation guide; wsl --install -d Ubuntu is the normal starting command. Restart if prompted.",
    "Confirm your distribution uses version 2, not WSL1. Open that distribution and install the Linux runtime and pinned Herdr dependency using docs/RUN.md.",
    "Keep Git repositories, controller state, Herdr, SSH keys and provider configuration in the Linux user environment (for example ~/projects), not on /mnt/c. Sign in to coding harnesses inside WSL2.",
    "Launch goblinsd in WSL2 and open its printed loopback Home URL. Do not expose the owner API or reuse a Windows-side login as proof of Linux authentication. A native Windows installer is not yet qualified.",
  ]},
  linux: {label:"Linux", steps:[
    "Use the documented, verified development package for your architecture, or build from source using docs/RUN.md.",
    "Install the pinned Herdr executable, Git and any harnesses in the same Linux user environment as goblinsd. Use the provider’s own login flow.",
    "Run the controller with a private state directory, open its loopback Home and inspect Doctor. Redis is optional.",
  ]},
  macos: {label:"macOS", steps:[
    "Use only an independently verified package or the documented native development build. The candidate DMG is not a production-signed release.",
    "Install the pinned Herdr binary and selected agent harnesses on the Mac, then complete their supported account logins.",
    "Use the Workshop menu to connect to or explicitly start the local controller. Closing the client does not stop Herdr. Follow docs/desktop-lifecycle.md before updates.",
  ]},
};

/** Also available with no registered project. This web client cannot manage
 * its own host process; native lifecycle controls must come from the shell. */
export function SetupHelp({ close, addProject, connections, ceo }: {
  close: () => void;
  addProject: () => void;
  connections: () => void;
  ceo: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const { api, connected, projects, catalog, resources, refresh, openProject, open } = useWorkspace();
  const [platform,setPlatform] = useState<HostPlatform>("windows");
  const [topic,setTopic] = useState("First project and agent");
  const [copied,setCopied] = useState("");
  const coordinator = useRemote("setup:ceo:" + connected, signal => connected ? api.ceo(signal) : Promise.resolve(null), 5000);
  const accounts = catalog?.document.auth_profiles.filter((item) => item.enabled && item.readiness === "declared_ready").length;
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => { if (element?.open) element.close(); };
  }, []);
  const dismiss = () => { dialog.current?.close(); close(); };
  const next = (action: () => void) => { dismiss(); action(); };
  const setupPrompt = `Guide me through ${topic.toLowerCase()} for ${guides[platform].label}. First inspect the scoped diagnostics and available configuration. Distinguish verified facts from untested capability. Give me the next safe step and explain which actions I must perform on the host. Do not install software, read credentials, pair machines, change permissions, start writable tasks or publish without my explicit approval.`;
  const copyPrompt = async () => {
    try { await navigator.clipboard.writeText(setupPrompt); setCopied("Guide request copied. Paste it into your CEO conversation when ready."); }
    catch { setCopied("Clipboard unavailable. Select and copy the guide request below."); }
  };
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
      <section className="setup-lifecycle" aria-label="Platform setup guide">
        <h3>Set up your machine</h3>
        <label>Execution environment<select aria-label="Execution environment" value={platform} onChange={e=>{setPlatform(e.target.value as HostPlatform);setCopied("");}}>
          {Object.entries(guides).map(([id,guide])=><option key={id} value={id}>{guide.label}</option>)}
        </select></label>
        <p className="muted small">Choose where the controller runs, not where this browser is open. These are instructions, not detected installation checks.</p>
        <ol>{guides[platform].steps.map(step=><li key={step}>{step}</li>)}</ol>
        <details><summary>Connect another machine</summary>
          <p>SSH Terminal uses the controller user's trusted known_hosts and local keys. Compare the server key with an independently verified fingerprint before connecting. Never paste keys or passwords into chat. Saving an SSH host does not grant agent execution or verify its remote capacity.</p>
          <p>Remote execution pairing requires a separate authenticated worker transport and explicit project grants. Do not substitute an SSH shell for a paired execution worker.</p>
          <button type="button" disabled={!connected||!projects.length} onClick={()=>next(()=>open("quick-connect"))}>Open Quick Connect</button>
        </details>
      </section>
      <section className="setup-lifecycle" aria-label="CEO guided setup">
        <h3>Ask your CEO for a guided setup</h3>
        <p>Get help with a specific next step using your assigned coordinator. Opening this guide never sends a model request or authorizes a mutation.</p>
        <label>Setup topic<select value={topic} onChange={e=>{setTopic(e.target.value);setCopied("");}}>
          {["First project and agent","Windows and WSL2 prerequisites","SSH host trust","Account login and readiness","Optional Redis and recovery","Workflow verification"].map(item=><option key={item}>{item}</option>)}
        </select></label>
        <label>Guide request<textarea readOnly rows={5} value={setupPrompt}/></label>
        <div className="inline-actions"><button type="button" onClick={()=>void copyPrompt()}>Copy guide request</button>
          <button type="button" className="arcade-keycap" disabled={!connected||coordinator.loading||!!coordinator.error||!coordinator.value} onClick={()=>{
            const target=coordinator.value;
            if(target) next(()=>openProject(target.project_id,"chat",target.chat_id));
          }}>Open assigned CEO</button></div>
        <p role="status" className="muted small">{copied || (!coordinator.value ? "Create or assign your CEO in the checkpoint above first." : "Review and send the request yourself in the assigned conversation.")}</p>
      </section>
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
