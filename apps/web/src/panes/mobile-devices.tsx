import { useState } from "react";
import { message, useRemote, useWorkspace } from "../workspace-state";
import type { MobilePairTicket } from "../workspace-api";
import { ErrorText } from "./shared";

export function MobileDevicesPane() {
  const { api, projects, connected } = useWorkspace();
  const remote = useRemote("portfolio:mobile", signal => api.mobileDevices(signal), 5000);
  const [label, setLabel] = useState("");
  const [scope, setScope] = useState<string[]>([]);
  const [portfolioCeo, setPortfolioCeo] = useState(false);
  const [ticket, setTicket] = useState<MobilePairTicket | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const issue = async () => {
    if (!window.confirm(portfolioCeo ? "Allow this device to access the CEO conversation, including portfolio-wide context and sending messages? The selected project grants still control task summaries and decision cards." : "Allow this device to see task summaries and answer owner questions for the selected projects?")) return;
    setBusy(true); setError(""); setTicket(null);
    try { setTicket(await api.issueMobilePairing({ label: label.trim(), project_ids: scope }, portfolioCeo)); setLabel(""); setScope([]); setPortfolioCeo(false); }
    catch (err) { setError(message(err)); }
    finally { setBusy(false); remote.refresh(); }
  };
  const revoke = async (id: string) => {
    if (!window.confirm("Revoke this pairing or device? New mobile requests will be denied.")) return;
    setBusy(true); setError("");
    try { await api.revokeMobileDevice(id); if (ticket?.ticket.device.id === id) setTicket(null); }
    catch (err) { setError(message(err)); }
    finally { setBusy(false); remote.refresh(); }
  };
  return <article className="attention-card">
    <h3>Mobile devices</h3>
    <ErrorText>{error || remote.error}</ErrorText>
    {remote.loading && !remote.value && <p>Checking mobile gateway configuration…</p>}
    {remote.value && !remote.value.origin && <p>Mobile access is disabled. Start the separate loopback gateway with an approved HTTPS proxy. See the operations guide.</p>}
    {remote.value?.origin && <>
      <p>Configured origin: {remote.value.origin}. HTTPS proxy reachability is not yet verified here.</p>
      <form className="compact-form" onSubmit={event => { event.preventDefault(); void issue(); }}>
        <label>Device name<input value={label} maxLength={128} onChange={event => setLabel(event.target.value)} placeholder="My phone" required /></label>
        <p>Select only the projects this device may access.</p>
        {projects.map(project => <label className="check" key={project.id}><input type="checkbox" checked={scope.includes(project.id)} onChange={event => { const checked = event.target.checked; setScope(current => checked ? [...current, project.id] : current.filter(id => id !== project.id)); }} />{project.name}</label>)}
        <label className="check"><input type="checkbox" checked={portfolioCeo} onChange={event => setPortfolioCeo(event.target.checked)} />Allow CEO conversation (portfolio-wide context; include the CEO home project)</label>
        <button className="primary" disabled={!connected || busy || !label.trim() || !scope.length || scope.length > 32}>Create one-time code</button>
      </form>
      {connected && !remote.error && ticket && <div className="compact-form"><p>Open {ticket.origin} on the phone and paste this code within ten minutes. Share it only with the intended device.</p>
        <label>Pairing code<input readOnly value={ticket.ticket.code} autoComplete="off" spellCheck={false} /></label>
        <button onClick={() => setTicket(null)}>Hide code</button></div>}
    </>}
    {remote.value?.devices.map(device => <div className="compact-form" key={device.id}>
      <strong>{device.label} · {device.status}</strong><p>{device.project_ids.length} project grant(s){device.portfolio_ceo ? " · CEO access" : ""} · expires {new Date(device.expires_at_ms).toLocaleString()}</p>
      {device.status !== "revoked" && device.status !== "expired" && <button disabled={!connected || busy} onClick={() => void revoke(device.id)}>Revoke</button>}
    </div>)}
  </article>;
}
