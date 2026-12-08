import { useEffect, useRef } from "react";
import { useArtPack, type GoblinRole } from "../GoblinArt";
import { WorkshopBanner, WorkshopRoute } from "../WorkshopUI";
import type { Appearance } from "../ArcadeUI";
import type { IconName } from "../Icon";
import type { PaneKind } from "../workspace-layout";
import { useRemote, useWorkspace } from "../workspace-state";
import { ErrorText, IconButton } from "./shared";

export const CEO_STARTUP_KEY = "goblins.preferences.ceo-on-start.v1";

export function restoreCeoPreference(): boolean {
  try { return localStorage.getItem(CEO_STARTUP_KEY) !== "off"; }
  catch { return true; }
}

export function SettingsPanel({ close, restoreCeo, onRestoreCeo, appearance, onAppearance, navigate, help }: {
  close: () => void;
  restoreCeo: boolean;
  onRestoreCeo: (enabled: boolean) => void;
  appearance: Appearance;
  onAppearance: (value: Appearance) => void;
  navigate: (kind: PaneKind) => void;
  help: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const {pack,selectPack}=useArtPack();
  const { api, connected, catalog, projects, resources, refresh } = useWorkspace();
  const cache = useRemote("settings:cache:" + connected, signal => connected ? api.orchestrationDiagnostics(signal) : Promise.resolve(null), 5000);
  const ceo = useRemote("settings:ceo:" + connected, signal => connected ? api.ceo(signal) : Promise.resolve(null), 5000);
  const diagnostics = cache.value;
  const routes: { icon: IconName; title: string; description: string; kind: PaneKind; role: GoblinRole }[] = [
    { icon: "comment", title: "CEO & portfolio", description: "Set up the coordinator, review plans and manage paired devices.", kind: "ceo", role: "ceo" },
    { icon: "plug", title: "Agents, accounts & MCP", description: "Configure harness profiles, credentials, environments, browser connections and tool grants.", kind: "connections", role: "builder" },
    { icon: "drive", title: "Resources & runtime", description: "Inspect CPU, memory, disk, queue reservations and terminal sessions.", kind: "resources", role: "tester" },
    { icon: "database", title: "Project memory & search", description: "Manage local context, committed-source indexes and optional semantic retrieval.", kind: "context", role: "planner" },
    { icon: "shield", title: "Verification & delivery", description: "Review gates and explicitly approve repository delivery.", kind: "verification", role: "reviewer" },
    { icon: "command-center", title: "Decisions & approvals", description: "Resolve only the issues requiring your judgment.", kind: "command-center", role: "finisher" },
  ];
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => { if (element?.open) element.close(); };
  }, []);
  const dismiss = () => { dialog.current?.close(); close(); };
  return <dialog ref={dialog} className="project-dialog setup-dialog control-panel" aria-labelledby="settings-title"
    onCancel={event => { event.preventDefault(); dismiss(); }}>
    <WorkshopBanner id="settings-title" chapter="Workshop · Control room" title="Settings"
      description="Configure your crew, tools, engine and recovery paths."
      role="planner" actions={<IconButton icon="close" title="Close settings" onClick={dismiss} />} />
    <section className="control-panel-section">
      <h3>General & startup</h3>
      <label className="appearance-choice">Appearance<select aria-label="Appearance" value={appearance} onChange={event => onAppearance(event.target.value === "minimal" ? "minimal" : "arcade")}><option value="arcade">Arcade</option><option value="minimal">Minimal</option></select></label>
      <label className="appearance-choice">Characters<select aria-label="Character pack" value={pack} onChange={event=>selectPack(event.target.value==="workshop"?"workshop":"classic")}><option value="classic">Original Goblins</option><option value="workshop">Pixel Workshop</option></select></label>
      <label className="settings-toggle"><input type="checkbox" checked={restoreCeo} onChange={e => onRestoreCeo(e.target.checked)} /><span><strong>Open CEO conversation on startup</strong><small>Restore the existing assigned conversation. Never starts another turn merely because Home opens.</small></span></label>
      <p className="muted small">{ceo.loading ? "Checking CEO assignment…" : ceo.error ? "CEO assignment unavailable." : ceo.value ? "CEO assigned: " + ceo.value.chat_id : "No CEO assigned. Create or assign one in CEO & portfolio."}</p>
    </section>
    <section className="control-panel-section">
      <h3>Configuration</h3>
      <div className="settings-route-grid">
        {routes.map(route => <WorkshopRoute key={route.kind}
          icon={route.icon} role={route.role} title={route.title} description={route.description}
          disabled={!projects.length} onClick={() => { dismiss(); navigate(route.kind); }} />)}
      </div>
      {!projects.length && <p className="muted small">Add a project in Help & setup to unlock project-scoped configuration.</p>}
    </section>
    <section className="control-panel-section">
      <h3>System health</h3>
      <dl className="settings-health">
        <dt>Controller</dt><dd>{connected ? "Connected" : "Disconnected"}</dd>
        <dt>Catalog</dt><dd>{catalog ? "Revision " + catalog.revision : "Unavailable"}</dd>
        <dt>Jobs</dt><dd>{resources ? resources.active_jobs + " active / " + resources.queued_jobs + " queued" : "Unavailable"}</dd>
        <dt>Durable state</dt><dd>SQLite WAL</dd>
        <dt>Redis cache</dt><dd>{!connected || cache.error ? "Unavailable" : !diagnostics ? "Checking…" : diagnostics.enabled ? "Configured" : "Disabled"}</dd>
        {connected && !cache.error && diagnostics?.enabled && <>
          <dt>Cache hits</dt><dd>{diagnostics.hits}</dd>
          <dt>SQLite reads</dt><dd>{diagnostics.sqlite_reads}</dd>
          <dt>Cache failures / rejected</dt><dd>{diagnostics.redis_errors} / {diagnostics.rejected_values}</dd>
          <dt>Busy fallbacks</dt><dd>{diagnostics.busy_fallbacks}</dd>
        </>}
      </dl>
      <ErrorText>{connected ? cache.error : ""}</ErrorText>
      <p className="muted small">Redis and embedding model connection details are owner-managed host settings. Changing them requires controller configuration and a controlled restart. No credentials are displayed here.</p>
      <button onClick={() => { refresh(); cache.refresh(); ceo.refresh(); }}>Refresh diagnostics</button>
    </section>
    <section className="control-panel-section">
      <h3>Help & lifecycle</h3>
      <p className="muted small">Get started, understand permissions, recover interrupted work, and find installation and update instructions.</p>
      <button onClick={() => { dismiss(); help(); }}>Open help & setup</button>
    </section>
    <div className="inline-actions"><button className="primary" onClick={dismiss}>Done</button></div>
  </dialog>;
}
