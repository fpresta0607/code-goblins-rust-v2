import { useId, useRef, useState } from "react";
import { WorkshopBanner, WorkshopRoute } from "../WorkshopUI";
import { message, uniqueId, useRemote, useWorkspace } from "../workspace-state";
import type { SshProfile } from "../workspace-api";
import { ErrorText, Status, type PaneProps } from "./shared";

const blankProfile = (): SshProfile => ({
  id: uniqueId("ssh-host"), label: "", hostname: "", username: "", port: 22,
});

export function QuickConnectPane({ project }: PaneProps) {
  const { api, connected, openProject, refresh, resources } = useWorkspace();
  const titleId = useId();
  const [mode, setMode] = useState<"ssh" | "host">("ssh");
  const [profile, setProfile] = useState(blankProfile);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const pending = useRef(false);
  const attempts = useRef(new Map<string, string>());
  const hosts = useRemote("ssh:"+project.id+":"+connected,
    signal => connected ? api.sshHosts(project.id, signal) : Promise.resolve([]), connected ? 2500 : 0);
  const workers = useRemote("workers:"+project.id+":"+connected,
    signal => connected ? api.workerHosts(project.id, signal) : Promise.resolve([]), connected && mode==="host" ? 5000 : 0);
  const run = async (action: () => Promise<void>) => {
    if (!connected || pending.current) return;
    pending.current = true;
    setBusy(true);
    setError("");
    try { await action(); }
    catch (err) { setError(message(err)); }
    finally {
      pending.current = false;
      setBusy(false);
      hosts.refresh(); workers.refresh(); refresh();
    }
  };
  const connect = (host: string, retry?: string) => run(async () => {
    const id = retry || attempts.current.get(host) || uniqueId("ssh");
    attempts.current.set(host, id);
    const session = await api.openSsh(project.id, host, id);
    attempts.current.delete(host);
    openProject(project.id, "terminal", session.id);
  });
  const fresh = connected && !hosts.error && !hosts.loading;
  return <section className="pane scroll-pane quick-connect" aria-label="Quick Connect">
    <WorkshopBanner id={titleId} chapter="Workshop · Connections" title="Quick Connect"
      description={"Choose how to reach a machine from "+project.name+"."} role="planner" />
    <div className="settings-route-grid quick-connect-routes">
      <WorkshopRoute icon="terminal" role="builder" title="SSH Terminal" description="Open a persistent host-verified shell." onClick={()=>setMode("ssh")} />
      <WorkshopRoute icon="plug" role="planner" title="Code Goblins Host" description="Workspace access or an execution worker." onClick={()=>setMode("host")} />
    </div>
    <ErrorText>{error}</ErrorText>
    {!connected && <p role="status">Controller offline. Connection state is unavailable.</p>}
    {mode==="ssh" ? <>
      <h3>SSH Terminal</h3>
      <p className="muted small">Trust the server key in this controller user's known_hosts file first. OpenSSH uses host-managed keys or the SSH agent. No private key or password belongs in this form. SSH access does not grant autonomous execution.</p>
      <form className="compact-form" onSubmit={e=>{
        e.preventDefault();
        void run(async()=>{ await api.saveSshHost(project.id,profile); setProfile(blankProfile()); });
      }}>
        <label>Host name<input required maxLength={80} value={profile.label} onChange={e=>setProfile(p=>({...p,label:e.target.value}))}/></label>
        <label>Hostname or IP<input required maxLength={253} value={profile.hostname} onChange={e=>setProfile(p=>({...p,hostname:e.target.value}))}/></label>
        <div className="compact-row">
          <label>SSH username<input required maxLength={64} value={profile.username} onChange={e=>setProfile(p=>({...p,username:e.target.value}))}/></label>
          <label>Port<input type="number" required min={1} max={65535} value={profile.port} onChange={e=>setProfile(p=>({...p,port:Number(e.target.value)}))}/></label>
        </div>
        <button className="arcade-keycap primary" disabled={!connected||busy}>Save SSH host</button>
      </form>
      <ErrorText>{hosts.error}</ErrorText>
      {fresh && hosts.value?.length===0 && <p className="muted small">No SSH hosts saved for this project.</p>}
      {hosts.value?.map(host=><article className="quick-host" key={host.profile.id}>
        <header><strong>{host.profile.label}</strong><Status value={!fresh?"unavailable":host.enabled?"configured":"revoked"}/></header>
        <p>{host.profile.username}@{host.profile.hostname}:{host.profile.port}</p>
        <p className="muted small">Role: SSH terminal. Remote capacity and harnesses not measured. OpenSSH verifies the key when connecting.</p>
        <div className="inline-actions">
          <button type="button" className="arcade-keycap" disabled={!fresh||busy||!host.enabled} onClick={()=>void connect(host.profile.id)}>
            {attempts.current.has(host.profile.id)?"Retry same admission":host.attempts.length?"Reconnect":"Open Terminal"}
          </button>
          <button type="button" disabled={!fresh||busy||!host.enabled} onClick={()=>{
            if(window.confirm("Revoke this saved SSH profile? Previously admitted terminals remain unchanged.")) void run(async()=>{await api.revokeSsh(project.id,host.profile.id);});
          }}>Revoke</button>
        </div>
        {!!host.attempts.length && <div className="quick-attempts">
          <strong className="small">Recent terminal attempts</strong>
          {host.attempts.map(attempt=><div className="quick-attempt" key={attempt.id}>
            <span>{attempt.id.slice(-8)} · {!fresh?"Unavailable":attempt.state==="running"?"SSH client running; inspect terminal for outcome":attempt.state.replaceAll("_"," ")}</span>
            {attempt.session_exists ? <button type="button" disabled={!fresh} onClick={()=>openProject(project.id,"terminal",attempt.id)}>Inspect terminal</button> :
              attempt.state==="not_admitted" && <button type="button" disabled={!fresh||busy||!host.enabled} onClick={()=>void connect(host.profile.id,attempt.id)}>Retry recorded admission</button>}
          </div>)}
        </div>}
      </article>)}
    </> : <>
      <h3>Code Goblins Host</h3>
      <article className="quick-host"><header><strong>Local controller</strong><Status value={connected?"connected":"unavailable"}/></header>
        <p>Authoritative workspace · Local Herdr execution</p>
        <p className="muted small">{connected&&resources ? resources.active_jobs+" active / "+resources.queued_jobs+" queued local jobs" : "Current capacity unavailable."}</p>
      </article>
      <p>Remote workspace joining and execution-worker pairing require authenticated transport and explicit owner grants. Neither is available in this candidate.</p>
      <div className="quick-host"><strong>Join a remote workspace</strong><p>Connect as a scoped client of a verified controller.</p><button type="button" disabled>Pair workspace (not available)</button></div>
      <div className="quick-host"><strong>Pair an execution worker</strong><p>Register verified machine identity, harness capabilities and project grants.</p><button type="button" disabled>Pair worker (not available)</button></div>
      <ErrorText>{workers.error}</ErrorText>
      {workers.value?.map(worker=><article className="quick-host" key={worker.id}>
        <header><strong>{worker.id}</strong><Status value={!connected||workers.error?"unavailable":worker.enabled?"ledger_only":"revoked"}/></header>
        <p>Worker ledger record · No authenticated transport</p>
        <p>Grants: {worker.project_ids.join(", ")}</p>
        <p className="muted small">{connected&&!workers.error&&worker.sample_fresh&&worker.sample ? worker.sample.free_cpu_slots+" reported free CPU slots" : "Capacity unavailable or stale"} · {worker.active_leases} held / {worker.uncertain_leases} uncertain leases (last ledger read). Harness capabilities unverified.</p>
        <button type="button" disabled={!connected||!!workers.error||busy||!worker.enabled} onClick={()=>{
          if(window.confirm("Revoke worker for every project? Held work becomes uncertain; this does not stop remote processes.")) void run(async()=>{await api.revokeWorker(worker.id);});
        }}>Revoke worker</button>
      </article>)}
    </>}
  </section>;
}
