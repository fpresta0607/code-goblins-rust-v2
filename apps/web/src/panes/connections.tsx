import { useState } from "react";
import { createConnectionsClient } from "../connections-api";
import { Icon } from "../Icon";
import { ownerToken } from "../owner-session";
import { ConnectorImport } from "../ui/connections/connector-import";
import { usePhone } from "../use-phone";
import { ProviderMark } from "../design-system/provider-mark";
import type {
  AcpDoctorReport,
  AcpListing,
  Approval,
  CatalogDocument,
  CatalogItem,
  McpCall,
  McpTool,
} from "../workspace-api";
import {
  message,
  useRemote,
  useViewState,
  useWorkspace,
} from "../workspace-state";
import { canFramePreview } from "../preview-frame";
import {
  Empty,
  ErrorText,
  IconButton,
  JsonResult,
  Status,
  Toolbar,
  type PaneProps,
} from "./shared";

type Category =
  "harnesses" | "mcp_servers" | "browsers" | "auth_profiles" | "environments";
const categories: { key: Category; name: string }[] = [
  { key: "harnesses", name: "Agents" },
  { key: "mcp_servers", name: "MCP" },
  { key: "browsers", name: "Browsers" },
  { key: "auth_profiles", name: "Auth" },
  { key: "environments", name: "Environments" },
];
const strings = (value: unknown): string[] =>
  Array.isArray(value)
    ? value.filter((v): v is string => typeof v === "string")
    : [];
const text = (value: unknown) => (typeof value === "string" ? value : "");
const lines = (value: string) =>
  value
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
const obj = (value: unknown): Record<string, unknown> =>
  value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
const argumentText = (value: unknown) =>
  Array.isArray(value)
    ? value
        .map((arg) =>
          obj(arg).kind === "project_dir"
            ? "{project_dir}"
            : text(obj(arg).value),
        )
        .join("\n")
    : "";
const argumentsFrom = (value: string) =>
  value
    .split("\n")
    .filter(Boolean)
    .map((value) =>
      value === "{project_dir}"
        ? { kind: "project_dir" }
        : { kind: "literal", value },
    );

function newItem(category: Category): CatalogItem {
  const base = { id: "", label: "", enabled: true, project_roots: [] };
  if (category === "harnesses")
    return {
      ...base,
      vendor: "claude_code",
      executable: "claude",
      arguments: [],
      protocol: "json_lines",
      capabilities: [
        "coding",
        "review",
        "structured_chat",
        "streaming",
        "resume",
      ],
      rank: 0,
      mcp_server_ids: [],
    };
  if (category === "mcp_servers")
    return {
      ...base,
      transport: { kind: "stdio", executable: "", arguments: [] },
      allowed_tools: [],
      approval_required: true,
    };
  if (category === "browsers")
    return { ...base, kind: "preview", url: "http://localhost:3000" };
  if (category === "auth_profiles")
    return { ...base, kind: "external_login", readiness: "unchecked" };
  return {
    ...base,
    backend: "local_herdr",
    mode: "inherit_core",
    inherit: [],
    set: {},
    unset: [],
  };
}

function ProfileSelect({
  label,
  value,
  items,
  onChange,
}: {
  label: string;
  value: unknown;
  items: CatalogItem[];
  onChange: (value: string | null) => void;
}) {
  return (
    <label>
      {label}
      <select
        value={text(value)}
        onChange={(event) => onChange(event.target.value || null)}
      >
        <option value="">Default / none</option>
        {items.map((item) => (
          <option value={item.id} key={item.id}>
            {item.label || item.id}
            {item.enabled === false ? " (disabled)" : ""}
          </option>
        ))}
      </select>
    </label>
  );
}

function AccountQuotas() {
  const { api, connected } = useWorkspace();
  const quotas = useRemote("dispatch:quotas", signal => api.accountQuotas(signal), 5000);
  return <details className="compact-form"><summary>Account allowance observations</summary>
    <p className="muted small">These are owner-imported provider measurements, not live provider API guarantees. Unknown, reset, or stale values cannot prove available allowance.</p>
    <ErrorText>{quotas.error}</ErrorText>
    {!connected && <p>Controller offline. Measurements are not current.</p>}
    {quotas.value?.length === 0 && <p>No dispatch policy accounts configured.</p>}
    {quotas.value?.map(account => <article className="attention-card" key={`${account.profile_id}:${account.model}`}>
      <strong>{account.profile_id} · {account.model}</strong>
      <p>{connected && !quotas.error ? account.state.replaceAll("_", " ") : "unavailable"}{connected && !quotas.error && account.minimum_fresh_percent != null ? ` · ${account.minimum_fresh_percent}% minimum observed` : ""}</p>
      <p className="muted small">Lanes: {account.lanes.join(", ")} · Reserve: {account.start_floor_percent}%{account.require_fresh_quota ? " · current evidence required" : ""}</p>
      {account.windows.map(window => <p className="muted small" key={window.window}>{window.window}: {window.remaining_percent}% at {new Date(window.observed_at_ms).toLocaleString()}{!connected || quotas.error || !window.fresh ? " (stale/unavailable)" : ""}</p>)}
    </article>)}
  </details>;
}

function AcpDoctor({ projectId, onSelect }: {
  projectId: string;
  onSelect: (id: string) => void;
}) {
  const { api, connected, catalog } = useWorkspace();
  const [report, setReport] = useState<AcpDoctorReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const check = async () => {
    if (!connected || !catalog || busy) return;
    setBusy(true);
    setReport(null);
    setError("");
    try { setReport(await api.acpDoctor()); }
    catch (err) { setError(message(err)); }
    finally { setBusy(false); }
  };
  const project = report?.harnesses.find(row => row.project_id === projectId);
  const current = connected && !!catalog && !!project &&
    report?.catalog_revision === catalog.revision &&
    project.acp_catalog_revision === catalog.revision &&
    project.acp_qualification === "configuration_only";
  const profiles = current ? project.acp_profiles : null;
  return <details className="compact-form">
    <summary>ACP connection Doctor</summary>
    <p className="muted small">Check local executable, account declarations, project scope, environment and registered driver support. This does not launch an adapter, log in, send a prompt or spend provider allowance.</p>
    <button type="button" disabled={!connected || !catalog || busy} onClick={() => void check()}>
      {busy ? "Checking…" : "Check ACP readiness"}
    </button>
    <ErrorText>{error}</ErrorText>
    {report && !current && <p role="status" className="callout">This report is unavailable for the current project or catalog revision. Run Doctor again.</p>}
    {current && <ErrorText>{project.acp_error}</ErrorText>}
    {profiles?.length === 0 && <p>No ACP profiles configured. Discover or add a trusted adapter first.</p>}
    {profiles?.map(profile => <article className="attention-card" key={profile.profile_id}>
      <strong>{profile.label}</strong>
      <p>{profile.eligible ? "Configuration eligible · live login not verified" : "Configuration blocked"}</p>
      <ul>{profile.reasons.filter(reason => reason.severity === "blocker" || reason.severity === "warning")
        .map((reason, index) => <li key={reason.code + ":" + index}>{reason.message}</li>)}</ul>
      <button type="button" onClick={() => onSelect(profile.profile_id)}>Edit {profile.label}</button>
    </article>)}
  </details>;
}

function AcpDirectory({ onSelect }: { onSelect: (agent: AcpListing) => void }) {
  const { api } = useWorkspace();
  const [rows, setRows] = useState<AcpListing[] | null>(null);
  const [filter, setFilter] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const browse = async () => {
    setLoading(true);
    setError("");
    try { setRows(await api.acpRegistry()); }
    catch (err) { setError(message(err)); }
    finally { setLoading(false); }
  };
  return <details className="compact-form"><summary>ACP agent directory</summary>
    <button disabled={loading} onClick={() => void browse()}>{loading ? "Loading…" : rows ? "Refresh directory" : "Load directory"}</button>
    <ErrorText>{error}</ErrorText>
    {rows && <><input aria-label="Search ACP agents" placeholder="Search agents" value={filter} onChange={e => setFilter(e.target.value)} />
      <ul>{rows.filter(row => (row.name + " " + row.id).toLowerCase().includes(filter.trim().toLowerCase())).map(row =>
        <li key={row.id}><strong>{row.name}</strong> · {row.version} · {row.distributions.join(", ")}<p>{row.description}</p><button type="button" onClick={() => onSelect(row)}>Configure agent</button></li>)}</ul>
    </>}
  </details>;
}

export function ConnectionsPane({ view, project }: PaneProps) {
  const { api, catalog, connected, refresh, notify, openProject } = useWorkspace();
  const isPhone = usePhone();
  const [isImporting, setImporting] = useState(false);
  const [state, patch] = useViewState(view.view_id, {
    category: "harnesses" as Category,
    selected: "",
    draft: null as CatalogItem | null,
    revision: 0,
    raw: "",
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const rows = catalog?.document[state.category] || [];
  const item = state.draft;
  const update = (values: Record<string, unknown>) =>
    item && patch({ draft: { ...item, ...values }, raw: "" });
  const select = (selected: CatalogItem | null) => {
    patch({
      selected: selected?.id || "",
      draft: selected ? structuredClone(selected) : newItem(state.category),
      revision: catalog?.revision || 0,
      raw: "",
    });
    setError("");
  };
  const configureAcp = (agent: AcpListing) => {
    // Registry metadata is discovery only. Never install, execute or enable
    // a command obtained from the directory without owner configuration.
    const id = ("acp-" + agent.id.replace(/[^A-Za-z0-9_-]/g, "-")).slice(0, 64);
    const existing = rows.find(row => row.id === id);
    if (existing) {
      setError("That profile ID already exists. Select it explicitly to edit, or choose a different ID.");
      return;
    }
    patch({
      selected: "",
      draft: {
        ...newItem("harnesses"),
        id,
        label: Array.from(agent.name.replace(/[\u0000-\u001f\u007f]/g, "").trim()).slice(0, 40).join("") || "ACP agent",
        vendor: "custom",
        protocol: "acp",
        enabled: false,
        executable: "",
        arguments: [],
        capabilities: ["structured_chat", "streaming"],
      },
      revision: catalog?.revision || 0,
      raw: "",
    });
    setError("");
  };
  const save = async () => {
    if (!catalog || !item) return;
    setBusy(true);
    setError("");
    try {
      const replacement = state.raw
        ? (JSON.parse(state.raw) as CatalogItem)
        : item;
      if (!replacement.id || !replacement.label)
        throw new Error("Give this connection an ID and a name.");
      if (!state.selected && rows.some((row) => row.id === replacement.id))
        throw new Error(
          "That connection ID already exists. Select it to edit.",
        );
      const document: CatalogDocument = {
        ...catalog.document,
        [state.category]: state.selected
          ? rows.map((row) => (row.id === state.selected ? replacement : row))
          : [...rows, replacement],
      };
      await api.saveCatalog({ ...catalog, revision: state.revision, document });
      patch({ selected: replacement.id, draft: null, raw: "" });
      refresh();
      notify("Connection saved.");
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy(false);
    }
  };
  const remove = async () => {
    if (
      !catalog ||
      !state.selected ||
      !window.confirm(
        "Remove this connection from the catalog? Existing jobs keep running. Referencing profiles may need updating.",
      )
    )
      return;
    setBusy(true);
    setError("");
    try {
      await api.saveCatalog({
        ...catalog,
        revision: state.revision,
        document: {
          ...catalog.document,
          [state.category]: rows.filter((row) => row.id !== state.selected),
        },
      });
      patch({ selected: "", draft: null });
      refresh();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy(false);
    }
  };
  const field = (name: string, label: string, placeholder = "") => (
    <label>
      {label}
      <input
        value={text(item?.[name])}
        placeholder={placeholder}
        onChange={(event) => update({ [name]: event.target.value })}
      />
    </label>
  );
  const choices = (name: string, label: string, values: string[]) => (
    <label>
      {label}
      <select
        value={text(item?.[name])}
        onChange={(event) => update({ [name]: event.target.value })}
      >
        {values.map((value) => (
          <option key={value} value={value}>
            {value.replaceAll("_", " ")}
          </option>
        ))}
      </select>
    </label>
  );
  const setLines = (name: string, label: string) => (
    <label>
      {label}
      <textarea
        rows={2}
        value={strings(item?.[name]).join("\n")}
        onChange={(event) => update({ [name]: lines(event.target.value) })}
      />
    </label>
  );
  const references = catalog && item && (
    <div className="compact-row">
      <ProfileSelect
        label="Authentication"
        value={item.auth_profile_id}
        items={catalog.document.auth_profiles}
        onChange={(auth_profile_id) => update({ auth_profile_id })}
      />
      <ProfileSelect
        label="Environment"
        value={item.environment_id}
        items={catalog.document.environments}
        onChange={(environment_id) => update({ environment_id })}
      />
    </div>
  );
  if (isImporting && !isPhone) {
    return (
      <section className="pane connections-pane" aria-label="Connections">
        <div className="ui scroll-pane">
          <ConnectorImport
            key={project.id}
            client={createConnectionsClient(ownerToken())}
            projects={[project]}
            onCancel={() => setImporting(false)}
            onSaved={() => {
              setImporting(false);
              refresh();
              notify("Connection saved.");
            }}
          />
        </div>
      </section>
    );
  }
  return (
    <section className="pane connections-pane" aria-label="Connections">
      <Toolbar>
        <button type="button" className="arcade-keycap" onClick={() => openProject(project.id, "quick-connect")}><Icon name="plug" /> Quick Connect</button>
        <div className="category-tabs" aria-label="Connection type">
          {categories.map((category) => (
            <button
              key={category.key}
              aria-pressed={state.category === category.key}
              onClick={() =>
                patch({
                  category: category.key,
                  selected: "",
                  draft: null,
                  raw: "",
                })
              }
            >
              {category.name}
            </button>
          ))}
        </div>
        <span className="toolbar-spacer" />
        {!isPhone && state.category === "mcp_servers" && (
          <button type="button" disabled={busy || !connected || !!item} onClick={() => setImporting(true)}>
            Import
          </button>
        )}
        <IconButton
          icon="plus"
          title="Add connection"
          onClick={() => select(null)}
        />
      </Toolbar>
      {state.category === "harnesses" && <>
        <AcpDirectory onSelect={configureAcp} />
        <AcpDoctor key={project.id} projectId={project.id} onSelect={id => {
          const profile = rows.find(row => row.id === id);
          if (profile) select(profile);
        }} />
        <AccountQuotas />
      </>}
      <div className="connection-workspace">
        <nav className="connection-list" aria-label="Connection profiles">
          {rows.map((row) => (
            <button
              key={row.id}
              className={state.selected === row.id ? "selected" : ""}
              onClick={() => select(row)}
            >
              <ProviderMark name={String(row.vendor || row.id)} fallback={String(row.label || row.id)}/>
              <span className={`connection-dot ${row.enabled ? "enabled" : ""}`} title={row.enabled?"Enabled":"Disabled"}/>
              <span>
                {row.label || row.id}
                <small>
                  {text(
                    row.vendor ||
                      row.kind ||
                      row.backend ||
                      obj(row.transport).kind,
                  ).replaceAll("_", " ")}
                </small>
              </span>
            </button>
          ))}
          {!rows.length && <p className="empty-note muted">No connections.</p>}
        </nav>
        <div className="connection-detail scroll-pane">
          <ErrorText>{error}</ErrorText>
          {item && catalog ? (
            <details
              className="connection-settings"
              open={state.category !== "mcp_servers" || !state.selected}
            >
              <summary>Connection settings</summary>
              <form
                className="compact-form"
                onSubmit={(event) => {
                  event.preventDefault();
                  void save();
                }}
              >
                <div className="compact-row">
                  <label>
                    Name
                    <input
                      value={text(item.label)}
                      onChange={(event) =>
                        update({ label: event.target.value })
                      }
                      required
                    />
                  </label>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={item.enabled === true}
                      onChange={(event) =>
                        update({ enabled: event.target.checked })
                      }
                    />
                    Enabled
                  </label>
                </div>
                <label>
                  ID
                  <input
                    value={item.id}
                    onChange={(event) => update({ id: event.target.value })}
                    disabled={!!state.selected}
                    required
                    pattern="[A-Za-z0-9._-]+"
                  />
                </label>
                {state.category === "harnesses" && (
                  <>
                    <div className="compact-row">
                      {choices("vendor", "Agent", [
                        "claude_code",
                        "codex",
                        "pi",
                        "custom",
                      ])}
                      {choices("protocol", "Protocol", [
                        "json_lines",
                        "json_rpc",
                        "acp",
                        "terminal",
                      ])}
                    </div>
                    {item.protocol === "acp" && <p className="muted small">Install the trusted adapter yourself, sign in using its supported account flow, enter its local executable and arguments, and select an authentication profile before enabling. Use this profile for chat or CEO. To opt into task stages, declare coding or review capabilities and configure required worktree containment. Live account qualification, approval callbacks and native takeover remain separate.</p>}
                    {field("executable", "Executable", item.protocol === "acp" ? "/path/to/adapter" : "claude")}
                    <label>
                      Arguments, one per line
                      <textarea
                        rows={2}
                        value={argumentText(item.arguments)}
                        onChange={(event) =>
                          update({
                            arguments: argumentsFrom(event.target.value),
                          })
                        }
                      />
                    </label>
                    {references}
                    {setLines("mcp_server_ids", "MCP server IDs, one per line")}
                    <ProfileSelect
                      label="Browser"
                      value={item.browser_profile_id}
                      items={catalog.document.browsers}
                      onChange={(browser_profile_id) =>
                        update({ browser_profile_id })
                      }
                    />
                    <details>
                      <summary>Routing capabilities</summary>
                      {setLines(
                        "capabilities",
                        "Declared capabilities, one per line",
                      )}
                      <label>
                        Preference rank
                        <input
                          type="number"
                          value={Number(item.rank || 0)}
                          onChange={(event) =>
                            update({ rank: Number(event.target.value) })
                          }
                        />
                      </label>
                      <p className="muted small">
                        The router also checks installed drivers, project scope,
                        and authentication readiness.
                      </p>
                    </details>
                  </>
                )}
                {state.category === "mcp_servers" && (
                  <>
                    <label>
                      Transport
                      <select
                        value={text(obj(item.transport).kind)}
                        onChange={(event) =>
                          update({
                            transport:
                              event.target.value === "stdio"
                                ? {
                                    kind: "stdio",
                                    executable: "",
                                    arguments: [],
                                  }
                                : { kind: "http", url: "" },
                          })
                        }
                      >
                        <option value="stdio">Local process (stdio)</option>
                        <option value="http">HTTP</option>
                      </select>
                    </label>
                    {obj(item.transport).kind === "stdio" ? (
                      <>
                        <label>
                          Executable
                          <input
                            value={text(obj(item.transport).executable)}
                            onChange={(event) =>
                              update({
                                transport: {
                                  ...obj(item.transport),
                                  executable: event.target.value,
                                },
                              })
                            }
                          />
                        </label>
                        <label>
                          Arguments, one per line
                          <textarea
                            rows={3}
                            value={argumentText(obj(item.transport).arguments)}
                            onChange={(event) =>
                              update({
                                transport: {
                                  ...obj(item.transport),
                                  arguments: argumentsFrom(event.target.value),
                                },
                              })
                            }
                          />
                        </label>
                      </>
                    ) : (
                      <label>
                        Server URL
                        <input
                          type="url"
                          value={text(obj(item.transport).url)}
                          onChange={(event) =>
                            update({
                              transport: {
                                ...obj(item.transport),
                                url: event.target.value,
                              },
                            })
                          }
                        />
                      </label>
                    )}
                    {references}
                    {setLines(
                      "allowed_tools",
                      "Allowed tool names, one per line",
                    )}
                    <p className="muted small">
                      An empty list permits no tool calls.
                    </p>
                    <label className="check">
                      <input
                        type="checkbox"
                        checked={item.approval_required !== false}
                        onChange={(event) =>
                          update({ approval_required: event.target.checked })
                        }
                      />
                      Require approval for tool calls
                    </label>
                  </>
                )}
                {state.category === "browsers" && (
                  <>
                    {choices("kind", "Browser type", [
                      "preview",
                      "external_url",
                      "controlled",
                    ])}
                    {field("url", "URL", "http://localhost:3000")}
                    {item.kind === "controlled" && (
                      <>
                        <label>
                          Control protocol
                          <select
                            value={text(item.control_protocol) || "mcp"}
                            onChange={(event) =>
                              update({ control_protocol: event.target.value })
                            }
                          >
                            <option value="mcp">MCP</option>
                          </select>
                        </label>
                        <ProfileSelect
                          label="Browser MCP server"
                          value={item.mcp_server_id}
                          items={catalog.document.mcp_servers}
                          onChange={(mcp_server_id) =>
                            update({ mcp_server_id, control_protocol: "mcp" })
                          }
                        />
                        <p className="muted small">
                          Use a configured browser MCP server with its
                          navigation, snapshot, or screenshot tools explicitly
                          allowed.
                        </p>
                      </>
                    )}
                    <ProfileSelect
                      label="Authentication"
                      value={item.auth_profile_id}
                      items={catalog.document.auth_profiles}
                      onChange={(auth_profile_id) =>
                        update({ auth_profile_id })
                      }
                    />
                  </>
                )}
                {state.category === "auth_profiles" && (
                  <>
                    {choices("kind", "Authentication", [
                      "external_login",
                      "environment",
                      "bearer_token",
                    ])}
                    {choices("readiness", "Login readiness", [
                      "unchecked",
                      "declared_ready",
                      "needs_login",
                    ])}
                    <p className="muted small">
                      Declared ready records your choice; the next operation
                      still checks the provider.
                    </p>
                    {field("login_url", "Login URL (optional)")}
                    {item.kind !== "external_login" && (
                      <>
                        <label>
                          Credential reference
                          <select
                            value={text(obj(item.credential).kind) || "file"}
                            onChange={(event) =>
                              update({
                                credential:
                                  event.target.value === "file"
                                    ? { kind: "file", path: "" }
                                    : { kind: "environment", name: "" },
                              })
                            }
                          >
                            <option value="file">Secret file</option>
                            <option value="environment">
                              Environment variable
                            </option>
                          </select>
                        </label>
                        <label>
                          {obj(item.credential).kind === "environment"
                            ? "Variable name"
                            : "Secret file path"}
                          <input
                            value={text(
                              obj(item.credential)[
                                obj(item.credential).kind === "environment"
                                  ? "name"
                                  : "path"
                              ],
                            )}
                            onChange={(event) =>
                              update({
                                credential:
                                  obj(item.credential).kind === "environment"
                                    ? {
                                        kind: "environment",
                                        name: event.target.value,
                                      }
                                    : {
                                        kind: "file",
                                        path: event.target.value,
                                      },
                              })
                            }
                            placeholder={
                              obj(item.credential).kind === "environment"
                                ? "MY_API_TOKEN"
                                : "/home/me/.config/secret"
                            }
                          />
                        </label>
                        {item.kind === "environment" &&
                          field(
                            "environment_variable",
                            "Target environment variable",
                          )}
                        <p className="muted small">
                          Store a reference, never paste a token here.
                        </p>
                      </>
                    )}
                  </>
                )}
                {state.category === "environments" && (
                  <>
                    {choices("backend", "Execution backend", [
                      "local_herdr",
                      "ssh",
                      "container",
                      "sprites",
                      "daytona",
                      "e2b",
                      "managed_agent_cloud",
                    ])}
                    {choices("mode", "Environment mode", [
                      "inherit_core",
                      "allowlist",
                    ])}
                    {setLines("inherit", "Inherited variable names")}
                    {setLines("unset", "Removed variable names")}
                    <p className="muted small">
                      Use the advanced profile to configure literal variables or
                      secret references. Unsupported backends remain ineligible.
                    </p>
                  </>
                )}
                <details>
                  <summary>Project scope & advanced profile</summary>
                  {setLines(
                    "project_roots",
                    "Allowed project roots (empty = all)",
                  )}
                  <label>
                    Full profile JSON
                    <textarea
                      className="json-editor"
                      rows={10}
                      value={state.raw || JSON.stringify(item, null, 2)}
                      onChange={(event) => {
                        const raw = event.target.value;
                        try {
                          const draft = JSON.parse(raw);
                          if (
                            !draft ||
                            typeof draft !== "object" ||
                            Array.isArray(draft)
                          )
                            throw new Error("Profile must be an object");
                          patch({ raw, draft });
                        } catch {
                          patch({ raw });
                        }
                      }}
                    />
                  </label>
                </details>
                <div className="inline-actions">
                  <button className="primary" disabled={!connected || busy}>
                    Save connection
                  </button>
                  <button
                    type="button"
                    onClick={() => patch({ draft: null, raw: "" })}
                  >
                    Close editor
                  </button>
                  {state.selected && (
                    <button
                      type="button"
                      className="danger"
                      onClick={() => void remove()}
                      disabled={busy}
                    >
                      Remove
                    </button>
                  )}
                </div>
              </form>
            </details>
          ) : (
            <Empty icon="plug" title="Select a connection">
              <p>Manage agents, tools, browsers, and login profiles.</p>
            </Empty>
          )}
          {state.category === "mcp_servers" &&
            state.selected &&
            rows.some((row) => row.id === state.selected) && (
              <McpTools
                projectId={project.id}
                serverId={state.selected}
                viewId={view.view_id}
              />
            )}
          <ApprovalList projectId={project.id} />
        </div>
      </div>
    </section>
  );
}

export function CallResult({ result }: { result: McpCall }) {
  const content = obj(result.result).content;
  return (
    <div className="operation-result">
      <div className="result-title">
        <Status value={result.state} />
        <span className="muted small">{result.tool}</span>
      </div>
      <ErrorText>{result.error}</ErrorText>
      {result.state === "awaiting_approval" && (
        <p className="callout">
          Review this exact request in Pending approvals.
        </p>
      )}
      {result.state === "uncertain" && (
        <p className="callout">
          The outcome is unknown. Inspect the external tool before taking
          another action.
        </p>
      )}
      {Array.isArray(content)
        ? content.map((block, index) => {
            const item = obj(block);
            if (item.type === "text")
              return (
                <pre className="tool-result" key={index}>
                  {text(item.text)}
                </pre>
              );
            if (
              item.type === "image" &&
              ["image/png", "image/jpeg", "image/webp"].includes(
                text(item.mimeType),
              ) &&
              typeof item.data === "string"
            )
              return (
                <img
                  key={index}
                  className="tool-image"
                  src={`data:${item.mimeType};base64,${item.data}`}
                  alt="Browser tool screenshot"
                />
              );
            return <JsonResult key={index} value={item} />;
          })
        : result.result != null && <JsonResult value={result.result} />}
    </div>
  );
}

function McpTools({
  projectId,
  serverId,
  viewId,
}: {
  projectId: string;
  serverId: string;
  viewId: string;
}) {
  const { api, catalog, operation, completeOperation, connected } =
    useWorkspace();
  const tools = useRemote(`mcp:${projectId}:${serverId}`, (signal) =>
    api.mcpTools(projectId, serverId, signal),
  );
  const [state, patch] = useViewState(`${viewId}:mcp:${serverId}`, {
    tool: "",
    arguments: "{}",
    approve: false,
  });
  const [result, setResult] = useState<McpCall | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const tool: McpTool | undefined = tools.value?.find(
    (tool) => tool.name === state.tool,
  );
  const allowed = strings(
    catalog?.document.mcp_servers.find((server) => server.id === serverId)
      ?.allowed_tools,
  );
  const call = async () => {
    setBusy(true);
    setError("");
    try {
      const args: unknown = JSON.parse(state.arguments);
      if (!args || typeof args !== "object" || Array.isArray(args))
        throw new Error("Tool arguments must be a JSON object.");
      const scope = `mcp:${projectId}:${serverId}:${state.tool}`;
      const result = await api.callMcp(
        projectId,
        serverId,
        state.tool,
        operation(scope, { arguments: args, approved: state.approve }),
        args,
        state.approve,
      );
      setResult(result);
      if (["complete", "denied"].includes(result.state))
        completeOperation(scope);
      patch({ approve: false });
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="mcp-tools">
      <h3>Tools</h3>
      <ErrorText>{tools.error || error}</ErrorText>
      <form
        className="compact-form"
        onSubmit={(event) => {
          event.preventDefault();
          void call();
        }}
      >
        <label>
          Tool
          <select
            aria-label="MCP tool"
            value={state.tool}
            onChange={(event) => {
              patch({ tool: event.target.value, approve: false });
              setResult(null);
            }}
          >
            <option value="">Select a tool</option>
            {tools.value?.map((tool) => (
              <option value={tool.name} key={tool.name}>
                {tool.name}
                {allowed.includes(tool.name) ? "" : " (not allowed)"}
              </option>
            ))}
          </select>
        </label>
        {tool && (
          <>
            <p className="muted small">{tool.description}</p>
            <details>
              <summary>Input schema</summary>
              <JsonResult value={tool.inputSchema} />
            </details>
            <label>
              Arguments
              <textarea
                className="json-editor"
                value={state.arguments}
                onChange={(event) =>
                  patch({ arguments: event.target.value, approve: false })
                }
                rows={5}
              />
            </label>
            <label className="check">
              <input
                type="checkbox"
                checked={state.approve}
                onChange={(event) => patch({ approve: event.target.checked })}
              />
              Approve this exact tool call
            </label>
            <button
              className="primary"
              disabled={!connected || busy || !allowed.includes(tool.name)}
            >
              {busy
                ? "Submitting…"
                : state.approve
                  ? "Run approved tool"
                  : "Submit tool request"}
            </button>
          </>
        )}
      </form>
      {result && <CallResult result={result} />}
    </section>
  );
}

function OperationHistory({ projectId }: { projectId: string }) {
  const { api } = useWorkspace();
  const history = useRemote(
    `mcp-history:${projectId}`,
    (signal) => api.mcpOperations(projectId, signal),
    5000,
  );
  const [selected, setSelected] = useState<McpCall | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  const unknown =
    history.value?.filter(
      (operation) =>
        operation.state === "uncertain" || operation.state === "pending",
    ) || [];
  if (!history.value?.length && !history.error) return null;
  return (
    <section className="tool-history">
      <ErrorText>{history.error || error}</ErrorText>
      {unknown.length > 0 && (
        <p className="callout">
          {unknown.length} tool operation
          {unknown.length === 1 ? " has" : "s have"} an unresolved outcome.
          Inspect the recorded result before another action.
        </p>
      )}
      <details>
        <summary>Tool history · {history.value?.length || 0}</summary>
        {history.value?.map((operation) => (
          <button
            className="operation-row"
            key={`${operation.server_id}:${operation.operation_id}`}
            disabled={!!busy}
            onClick={async () => {
              setBusy(operation.operation_id);
              setError("");
              try {
                setSelected(
                  await api.mcpOperation(
                    projectId,
                    operation.server_id,
                    operation.operation_id,
                  ),
                );
              } catch (error) {
                setError(message(error));
              } finally {
                setBusy("");
              }
            }}
          >
            <span>
              {operation.tool}
              <small>{operation.server_id}</small>
            </span>
            <Status value={operation.state} />
          </button>
        ))}
      </details>
      {selected && (
        <>
          <p className="muted small">
            Recorded operation {selected.operation_id}
          </p>
          <CallResult result={selected} />
        </>
      )}
    </section>
  );
}

export function ApprovalList({ projectId, operationId }: { projectId: string; operationId?: string }) {
  const { api, connected, refresh } = useWorkspace();
  const approvals = useRemote(
    `approvals:${projectId}:${operationId || "all"}`,
    (signal) => api.approvals(signal),
    2500,
  );
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [result, setResult] = useState<McpCall | null>(null);
  const waiting =
    approvals.value?.filter(
      (row) =>
        row.project_id === projectId && row.state === "awaiting_approval" && (!operationId || operationId === row.operation_id),
    ) || [];
  const decide = async (approval: Approval, approve: boolean) => {
    if (
      approve &&
      !window.confirm(
        `Run ${approval.tool} on ${approval.server_id} with the displayed arguments?`,
      )
    )
      return;
    setBusy(approval.operation_id);
    setError("");
    try {
      setResult(await api.decideApproval(approval, approve));
      approvals.refresh();
      refresh();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  if (!waiting.length && !error && !result) {
    if (operationId) return <Empty icon="shield" title={approvals.loading ? "Loading request" : approvals.error || !connected ? "Request unavailable" : "Request is no longer pending"}><ErrorText>{approvals.error}</ErrorText></Empty>;
    return <OperationHistory projectId={projectId} />;
  }
  return (
    <section className="approval-list">
      <h3>Pending approvals</h3>
      <ErrorText>{error || approvals.error}</ErrorText>
      {waiting.map((approval) => (
        <article className="approval-card" key={approval.operation_id}>
          <strong>{approval.tool}</strong>
          <p className="muted small">{approval.server_id}</p>
          <JsonResult value={approval.arguments} />
          <div className="inline-actions">
            <button
              disabled={!!busy || !connected || !!approvals.error}
              onClick={() => void decide(approval, false)}
            >
              Deny
            </button>
            <button
              className="primary"
              disabled={!!busy || !connected || !!approvals.error}
              onClick={() => void decide(approval, true)}
            >
              Approve once
            </button>
          </div>
        </article>
      ))}
      {result && <CallResult result={result} />}
      {!operationId && <OperationHistory projectId={projectId} />}
    </section>
  );
}

export function BrowserPane({ view, project }: PaneProps) {
  const { api, catalog, open, connected, operation, completeOperation } =
    useWorkspace();
  const [state, patch] = useViewState(view.view_id, { profile: "", url: "" });
  const [reload, setReload] = useState(0);
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [result, setResult] = useState<McpCall | null>(null);
  const profiles =
    catalog?.document.browsers.filter((profile) => profile.enabled) || [];
  const profile =
    profiles.find((profile) => profile.id === state.profile) || profiles[0];
  let url: URL | null = null;
  try {
    if (profile) {
      const candidate = new URL(text(profile.url));
      if (
        ["http:", "https:"].includes(candidate.protocol) &&
        !candidate.username &&
        !candidate.password
      )
        url = candidate;
    }
  } catch {
    /* Server validates catalog URLs; invalid drafts never become navigation. */
  }
  const control = async (action: "navigate" | "snapshot" | "screenshot") => {
    if (!profile) return;
    setBusy(action);
    setError("");
    const next = action === "navigate" ? state.url || url?.href : undefined;
    const scope = `browser:${project.id}:${profile.id}:${action}`;
    try {
      const result = await api.browserAction(
        project.id,
        profile.id,
        operation(scope, { action, url: next }),
        action,
        next,
        false,
      );
      setResult(result);
      if (["complete", "denied"].includes(result.state))
        completeOperation(scope);
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  return (
    <section className="pane browser-pane" aria-label="Browser">
      <Toolbar>
        <select
          aria-label="Browser profile"
          value={profile?.id || ""}
          onChange={(event) => {
            patch({ profile: event.target.value, url: "" });
            setResult(null);
          }}
        >
          <option value="" disabled>
            Select a browser
          </option>
          {profiles.map((profile) => (
            <option key={profile.id} value={profile.id}>
              {profile.label || profile.id}
            </option>
          ))}
        </select>
        <span className="toolbar-spacer" />
        <IconButton
          icon="settings"
          title="Manage browser connections"
          onClick={() => open("connections")}
        />
        {url && (
          <a
            className="icon-button"
            href={url.href}
            target="_blank"
            rel="noopener noreferrer"
            aria-label="Open browser in new tab"
            title="Open in new tab"
          >
            <Icon name="external" />
          </a>
        )}
      </Toolbar>
      <ErrorText>{error}</ErrorText>
      {!profile ? (
        <Empty icon="screen" title="Connect a browser">
          <p>Add a local preview or a browser MCP connection.</p>
          <button onClick={() => open("connections")}>
            Manage connections
          </button>
        </Empty>
      ) : profile.kind === "preview" &&
        url &&
        url.origin !== window.location.origin &&
        canFramePreview(url) ? (
        <>
          <div className="browser-address">
            <span>{url.href}</span>
            <IconButton
              icon="refresh"
              title="Reload preview"
              onClick={() => setReload((value) => value + 1)}
            />
          </div>
          <iframe
            key={`${profile.id}:${reload}`}
            title={`${profile.label || profile.id} preview`}
            src={url.href}
            sandbox="allow-scripts allow-forms allow-same-origin"
            referrerPolicy="no-referrer"
          />
          <p className="preview-note">
            If this site blocks embedding, open it in a new tab.
          </p>
        </>
      ) : profile.kind === "controlled" ? (
        <div className="scroll-pane browser-control">
          <form
            className="browser-navigation"
            onSubmit={(event) => {
              event.preventDefault();
              void control("navigate");
            }}
          >
            <input
              aria-label="Browser destination"
              type="url"
              value={state.url}
              placeholder={url?.href || "https://…"}
              onChange={(event) => patch({ url: event.target.value })}
            />
            <button disabled={!connected || !!busy}>Navigate</button>
          </form>
          <div className="inline-actions">
            <button
              disabled={!connected || !!busy}
              onClick={() => void control("snapshot")}
            >
              Read page
            </button>
            <button
              disabled={!connected || !!busy}
              onClick={() => void control("screenshot")}
            >
              Screenshot
            </button>
          </div>
          <ErrorText>
            {!catalog?.runtime?.browser_controls.includes("mcp")
              ? "The controller has no browser MCP driver available."
              : ""}
          </ErrorText>
          {result ? (
            <CallResult result={result} />
          ) : (
            <Empty icon="screen" title="Browser tools">
              <p>
                Navigate, read the page, or capture a screenshot through{" "}
                {text(profile.mcp_server_id) || "the configured MCP server"}.
              </p>
            </Empty>
          )}
          <ApprovalList projectId={project.id} />
        </div>
      ) : (
        <Empty
          icon="screen"
          title={
            profile.kind === "preview"
              ? "Open this preview separately"
              : "External browser"
          }
        >
          {url && (
            <a
              className="button primary"
              href={url.href}
              target="_blank"
              rel="noopener noreferrer"
            >
              Open {profile.label || profile.id}
              <Icon name="external" />
            </a>
          )}
        </Empty>
      )}
    </section>
  );
}
