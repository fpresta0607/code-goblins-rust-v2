import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { VisualMessage } from "./visual-message";
import { visualInstruction } from "../visual-schema";
import { assistantText } from "../chat-text";
import { useTurnObservation } from "../use-turn-observation";
import { readProviderConfig } from "../provider-config";
import { Icon } from "../Icon";
import { ActivityPips, MetadataLine, QuietStatus, QuestWelcome } from "../design-system/primitives";
import { ProviderIdentity, ProviderMark } from "../design-system/provider-mark";
import { HomeCrewStrip } from "./home-crew";
import { GoblinWelcome } from "../GoblinArt";
import { PixelGoblin } from "../ArcadeUI";
import { SpeechControls } from "../SpeechControls";
import { roleForChat, ROLE_LABEL, providerLabel, type CrewRole } from "../session-identity";
import { PANE_META, type PaneKind } from "../workspace-layout";
import {
  activeTurn,
  message,
  uniqueId,
  useViewState,
  useWorkspace,
} from "../workspace-state";
import { PERMISSION_MODES } from "../ui/permission-mode-picker";
import type { ApprovalMode, ChatTurn, ExecutionTarget, RouteSelection, QueuedMessage, QueueAction } from "../workspace-api";
import {
  ErrorText,
  IconButton,
  Status,
  Toolbar,
  type PaneProps,
} from "./shared";

function Turn({ chatId, projectId, turn, agent, role, fresh, onChoice }: { chatId: string; projectId: string; turn: ChatTurn; agent: string; role: CrewRole; fresh: boolean; onChoice?: (text: string) => void }) {
  const { api, open } = useWorkspace();
  const {events,error} = useTurnObservation(api,chatId,turn);
  const text = assistantText(events);
  // Snapshots replace earlier reports, and are never interpreted as
  // authorization, verification, or subscription allowance.
  const latest = (kind: string) => {
    for (let i = events.length - 1; i >= 0; i--) {
      if (events[i].kind === kind) return events[i].data;
    }
    return undefined;
  };
  const plan = latest("agent_plan");
  const context = latest("context_usage");
  const capability = latest("acp_capabilities");
  const reportedConfig = readProviderConfig(latest("acp_config_options"));
  const reportedModel = reportedConfig.find(option=>option.category==="model");
  const confirmedConfig = latest("configuration");
  const confirmedModel = typeof confirmedConfig?.model === "string" ? confirmedConfig.model.slice(0,128) : undefined;
  const confirmedEffort = typeof confirmedConfig?.effort === "string" ? confirmedConfig.effort.slice(0,128) : undefined;
  const entries = Array.isArray(plan?.entries) ? plan.entries.slice(0, 32).filter((entry): entry is { content: string; status: string } =>
    !!entry && typeof entry === "object" && typeof entry.content === "string" &&
    ["pending", "in_progress", "completed"].includes(entry.status)) : [];
  const used = context?.used;
  const size = context?.size;
  const contextKnown = typeof used === "number" && Number.isSafeInteger(used) && used >= 0 &&
    typeof size === "number" && Number.isSafeInteger(size) && size > 0;
  const tools = events.filter((event) =>
    ["tool_start", "tool_update", "tool_end", "permission_requested", "permission_response", "permission_denied", "error"].includes(
      event.kind,
    ),
  );
  return (
    <article className="chat-turn">
      <div className="user-message">
        <span>You</span>
        <p>{turn.text}</p>
      </div>
      <div className="assistant-message">
        <div className="message-author">
          <PixelGoblin role={role} activity={fresh && turn.state === "running" ? "Working" : fresh && turn.state === "queued" ? "Queued" : undefined} />
          <div className="session-author-copy"><strong>{ROLE_LABEL[role]}</strong><MetadataLine items={[<ProviderIdentity name={agent} label={agent}/>,reportedModel?.selected_name,<QuietStatus tone={!fresh?"neutral":turn.state==="running"?"live":turn.state==="uncertain"?"attention":turn.state==="failed"?"error":"neutral"}>{!fresh&&["running","queued","cancelling"].includes(turn.state)?"Last reported: "+turn.state:turn.state==="uncertain"?"Needs your attention":turn.state==="running"?"Working":turn.state.replaceAll("_"," ")}</QuietStatus>]}/></div>
        </div>
        {entries.length > 0 && (
          <details className="tool-activity" open={turn.state === "running"}>
            <summary>Agent plan · {entries.filter(entry => entry.status === "completed").length}/{entries.length} reported complete</summary>
            <ol>
              {entries.map((entry, index) => (
                <li key={index}><Status value={entry.status} /> {entry.content}</li>
              ))}
            </ol>
            {plan?.truncated === true && <p className="muted small">Additional plan entries omitted.</p>}
            <p className="muted small">Agent-reported progress, not verification.</p>
          </details>
        )}
        {contextKnown && (
          <p className="muted small">Context: {used.toLocaleString()} / {size.toLocaleString()} tokens (agent-reported, not account quota)</p>
        )}
        {capability && (
          <details className="tool-activity">
            <summary>ACP connection · v1</summary>
            {reportedConfig.length ? <div className="provider-config-summary">
              {reportedConfig.map(option=><details key={option.category}>
                <summary><MetadataLine items={[({model:"Model",mode:"Mode",thought_level:"Effort"})[option.category],option.selected_name]}/></summary>
                <small className="muted">{option.truncated?"Partial provider-reported options":"Provider-reported options"} · read only</small>
                <ul>{option.choices.map(choice=><li key={choice.value}>{choice.name}{choice.value===option.selected?" · Selected":""}</li>)}</ul>
              </details>)}
            </div> : (confirmedModel || confirmedEffort) && <p><MetadataLine items={["Confirmed at setup",confirmedModel,confirmedEffort]}/></p>}
            <p>Session loading: {capability.load_session === true ? "Advertised" : "Not advertised"}.</p>
            <p>Permission callbacks: {capability.permission_policy === "owner_once" ? "Single-use owner decision in Command Center" : "Cancelled"}. Direct filesystem and terminal callbacks: disabled.</p>
            {capability.permission_policy === "owner_once" && <button type="button" onClick={() => open("command-center")}>Open Command Center</button>}
            <p className="muted small">Negotiated capabilities do not prove live account qualification.</p>
          </details>
        )}
        {tools.length > 0 && (
          <details className="tool-activity">
            <summary>
              {tools.length} tool event{tools.length === 1 ? "" : "s"}
            </summary>
            {tools.map((event) => (
              <div key={event.seq}>
                <strong>{event.kind.replaceAll("_", " ")}</strong>
                {event.text && <p>{event.text}</p>}
                <pre>{JSON.stringify(event.data, null, 2)}</pre>
              </div>
            ))}
          </details>
        )}
        {text ? (
          <>
            <VisualMessage projectId={projectId} text={text} streaming={["queued", "running", "cancelling"].includes(turn.state)} onChoice={onChoice} />
            {fresh && turn.state === "running" && <p className="muted arcade-activity" data-live="true" role="status"><ActivityPips live={true}>Receiving response…</ActivityPips></p>}
          </>
        ) : ["queued", "running"].includes(turn.state) ? (
          <p className="muted arcade-activity" data-live={fresh && turn.state === "running"} role="status">
            <ActivityPips live={fresh && turn.state === "running"}>
              {!fresh ? "Last reported activity; refresh to confirm." : turn.state === "queued" ? "Waiting for capacity…" : "Working…"}
            </ActivityPips>
          </p>
        ) : (
          <p className="muted">No assistant message was recorded.</p>
        )}
        <ErrorText>{turn.error || error}</ErrorText>
        {turn.state === "uncertain" && (
          <p className="callout">
            The turn ended without a confirmed result. Inspect its session
            before starting another conversation.
          </p>
        )}
        {turn.session_id && (
          <button
            className="text-button"
            onClick={() => open("terminal", turn.session_id)}
          >
            <Icon name="terminal" />
            Inspect session
          </button>
        )}
      </div>
    </article>
  );
}

export function ChatPane({ view, project, bind }: PaneProps) {
  const {
    api,
    catalog,
    chats,
    ceoBinding,
    taskRecords,
    crewFresh,
    connected,
    refresh,
    notify,
    operation,
    completeOperation,
    projects,
    openProject,
    open,
  } = useWorkspace();
  const [state, patch] = useViewState(view.view_id, {
    text: "",
    visual: false,
    chat_id: uniqueId("chat"),
    folderId: project.id,
    harness: "",
    model: "",
    auth: "",
    target: "auto" as ExecutionTarget,
    mcp: [] as string[],
    steer_id: "",
  });
  const [permission, setPermission] = useState<ApprovalMode | "project_readonly">("supervised");
  const [hasConfirmed, setConfirmed] = useState(false);
  const folder = view.reference_id ? project : projects.find((item) => item.id === state.folderId);
  const chat = chats.find(
    (chat) => chat.cwd === folder?.cwd && chat.id === (view.reference_id || state.chat_id),
  );
  const projectChats = chats.filter((chat) => chat.cwd === project.cwd);
  const harnesses =
    catalog?.document.harnesses.filter(
      (item) =>
        item.enabled === true &&
        Array.isArray(item.capabilities) &&
        item.capabilities.includes("structured_chat"),
    ) || [];
  const harness = state.harness || harnesses.find(item => item.protocol === "json_lines")?.id || "";
  const active = activeTurn(chat);
  const pendingMessages = chat?.message_queue || [];
  const steering = chat?.live_steering;
  const steeringResult = steering?.operations.find(item => item.id === state.steer_id);
  const queueing = !!chat && (!!active || pendingMessages.length > 0 || !!chat.takeovers?.some(item => ["queued", "running", "cancelling", "uncertain"].includes(item.state)));
  const takeover = chat?.takeovers?.find((item) =>
    ["queued", "running", "cancelling", "uncertain"].includes(item.state),
  );
  const lastTakeover = takeover || chat?.takeovers?.at(-1);
  const canTakeover =
    chat?.kind !== "acp" && !!chat?.turns.at(-1)?.provider_session_id && !active && !takeover && !pendingMessages.length;
  const [busy, setBusy] = useState(false);
  const sending = useRef(false);
  const [editing, setEditing] = useState<{chat: string; id: string; revision: number; text: string} | null>(null);
  const [error, setError] = useState("");
  const [options, setOptions] = useState(false);
  const [toolsOpen, setToolsOpen] = useState(false);
  const toolsMenu = useRef<HTMLDivElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const messageInput = useRef<HTMLTextAreaElement>(null);
  const pendingSelection = useRef<{field: HTMLTextAreaElement; value: string; position: number} | null>(null);
  // Restore selection after the controlled value commits, not in a later frame
  // that could steal the selection from the owner's next edit.
  useLayoutEffect(() => {
    const selection = pendingSelection.current;
    if (!selection) return;
    pendingSelection.current = null;
    if (messageInput.current !== selection.field || selection.field.value !== selection.value) return;
    selection.field.focus();
    selection.field.setSelectionRange(selection.position, selection.position);
  });
  const profile = harnesses.find((item) => item.id === harness);
  const isNew = !chat?.turns.length;
  const isAcp = profile?.protocol === "acp";
  const isPlan = permission === "project_readonly";
  const requiresConfirmation = isAcp && permission === "full_access" && !hasConfirmed;
  const canStart = !!folder && !!profile && !view.reference_id && !requiresConfirmation;
  const [historyWindow, setHistoryWindow] = useState(30);
  useEffect(() => setHistoryWindow(30), [chat?.id]);
  const role = chat ? roleForChat(chat.id, ceoBinding, taskRecords) : "neutral";
  const agentLabel = chat ? providerLabel(chat.kind) : String(profile?.name || profile?.label || "Agent");
  useEffect(() => {
    if (!toolsOpen) return;
    const close = (event: PointerEvent) => {
      if (!toolsMenu.current?.contains(event.target as Node)) setToolsOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setToolsOpen(false);
        toolsMenu.current?.querySelector<HTMLButtonElement>("button")?.focus();
      }
    };
    document.addEventListener("pointerdown", close);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", close);
      document.removeEventListener("keydown", escape);
    };
  }, [toolsOpen]);
  const selection: RouteSelection = harness
    ? { mode: "explicit", profile_id: harness }
    : { mode: "auto" };
  const submit = async () => {
    if (
      !connected ||
      busy || sending.current ||
      !state.text.trim() ||
      !folder || (!chat && !canStart)
    )
      return;
    const draft = state.text.trim();
    const text = state.visual ? visualInstruction(draft) : draft;
    sending.current = true;
    setBusy(true);
    setError("");
    try {
      const current =
        chat ||
        (await api.createChat({
          id: state.chat_id,
          title: draft.slice(0, 70),
          project_id: folder.id,
          selection,
          sandbox: { mode: isPlan ? "project_readonly" : "project_write" },
          execution_target: state.target || "auto",
          ...(profile?.protocol !== "acp" && state.model.trim() ? { model: state.model.trim() } : {}),
        }));
      if (!chat && isAcp && permission !== "project_readonly" && permission !== "supervised") {
        await api.setPermissionMode(current.id, permission);
      }
      if (folder.id === project.id) bind(current.id, current.title || "Chat");
      // Existing conversations use one submission path regardless of a
      // concurrent turn finishing or another client sending a message.
      const scope = `message:${current.id}`;
      const id = operation(scope, { text });
      await api.enqueueMessage(current.id, { id, text });
      completeOperation(scope);
      if (folder.id !== project.id) {
        patch({ text: "", folderId: project.id, chat_id: uniqueId("chat") });
        setPermission("supervised");
        setConfirmed(false);
        openProject(folder.id, "chat", current.id);
        return;
      }
      patch({ text: "" });
      refresh();
      requestAnimationFrame(() =>
        scroll.current?.scrollTo({
          top: scroll.current.scrollHeight,
          behavior: "smooth",
        }),
      );
    } catch (error) {
      setError(message(error));
      refresh();
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  const steer = async () => {
    if (!chat || !steering?.available || !active || active.id !== steering.turn_id ||
        !connected || busy || sending.current || !state.text.trim()) return;
    const text = state.text.trim();
    const scope = `steer:${chat.id}:${active.id}`;
    sending.current = true;
    setBusy(true);
    setError("");
    try {
      const id = operation(scope, { text });
      await api.steerTurn(chat.id, active.id, { id, text });
      completeOperation(scope);
      patch({ text: "", steer_id: id });
    } catch (err) {
      setError(message(err));
    } finally {
      sending.current = false;
      setBusy(false);
      refresh();
    }
  };
  const controlMessage = async (item: QueuedMessage, action: QueueAction) => {
    if (!chat || busy || sending.current || !connected) return;
    sending.current = true;
    setBusy(true); setError("");
    try {
      await api.queueAction(chat.id, item.id, action);
      setEditing(null);
      refresh();
    } catch (err) { setError(message(err)); refresh(); }
    finally { sending.current = false; setBusy(false); }
  };
  const cancel = async () => {
    if (!chat || (!active && !takeover) || busy) return;
    setBusy(true);
    setError("");
    const scope = active
      ? `cancel-turn:${chat.id}:${active.id}`
      : `cancel-takeover:${chat.id}:${takeover!.operation_id}`;
    try {
      if (active)
        await api.cancelTurn(chat.id, active.id, operation(scope, {}));
      else
        await api.cancelTakeover(
          chat.id,
          takeover!.operation_id,
          operation(scope, {}),
        );
      completeOperation(scope);
      refresh();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy(false);
    }
  };
  const takeOver = async () => {
    if (!chat || busy || !canTakeover) return;
    setBusy(true);
    setError("");
    const scope = `takeover:${chat.id}`;
    try {
      const record = await api.takeoverChat(chat.id, operation(scope, {}));
      completeOperation(scope);
      refresh();
      open("terminal", record.session_id);
    } catch (error) {
      setError(message(error));
      refresh();
    } finally {
      setBusy(false);
    }
  };
  return (
    <section
      className={`pane chat-pane ${isNew ? "is-new" : "has-conversation"}${role==="ceo"?" ceo-chat":""}`}
      aria-label={chat?.title ? `Chat: ${chat.title}` : "New chat"}
    >
      <Toolbar>
        <PixelGoblin role={role} />
        <select
          aria-label="Chat conversation"
          disabled={busy}
          value={chat?.id || ""}
          onChange={(event) =>
            event.target.value
              ? bind(
                  event.target.value,
                  projectChats.find((chat) => chat.id === event.target.value)
                    ?.title || "Chat",
                )
              : notify("Use + Chat for an independent conversation.")
          }
        >
          <option value="">New conversation</option>
          {projectChats.map((chat) => (
            <option value={chat.id} key={chat.id}>
              {chat.title || chat.id}
            </option>
          ))}
        </select>
        <span className="toolbar-spacer" />
        {takeover ? (
          <button
            className="text-button takeover-button"
            onClick={() => open("terminal", takeover.session_id)}
          >
            <Icon name="terminal" />
            Open takeover
          </button>
        ) : (
          canTakeover && (
            <button
              className="text-button takeover-button"
              disabled={!connected || busy}
              onClick={() => void takeOver()}
            >
              <Icon name="terminal" />
              Take over
            </button>
          )
        )}
        <IconButton
          icon="settings"
          title="Chat routing options"
          onClick={() => setOptions((old) => !old)}
        />
      </Toolbar>
      {role==="ceo" && chat && <HomeCrewStrip projectId={project.id}/>}
      {options && (
        <div className="routing-options">
          {chat ? <>
            <dl className="compact-definition">
              <div><dt>Agent</dt><dd>{providerLabel(chat.kind)}</dd></div>
              <div><dt>Recorded model</dt><dd>{chat.model || "Not reported"}</dd></div>
              <div><dt>Session configuration</dt><dd>Controller-managed</dd></div>
            </dl>
            <p className="muted small">The saved session's full profile is not exposed here.</p>
          </> : <>
          <label>
            Model
            <input
              value={state.model}
              onChange={(event) => patch({ model: event.target.value })}
              placeholder="Harness default"
              disabled={!!chat || profile?.protocol === "acp"}
            />
          </label>
          <dl className="compact-definition">
            <div>
              <dt>Authentication</dt>
              <dd>
                {typeof profile?.auth_profile_id === "string"
                  ? profile.auth_profile_id
                  : "Harness default"}
              </dd>
            </div>
            <div>
              <dt>Environment</dt>
              <dd>
                {typeof profile?.environment_id === "string"
                  ? profile.environment_id
                  : "Local default"}
              </dd>
            </div>
            <div>
              <dt>MCP connections</dt>
              <dd>
                {Array.isArray(profile?.mcp_server_ids)
                  ? profile.mcp_server_ids.join(", ") || "None configured"
                  : "None configured"}
              </dd>
            </div>
          </dl>
          </>}
          <button onClick={() => open("connections")}>
            Manage connections
          </button>
        </div>
      )}
      <div className="chat-messages" ref={scroll}>
        {chat?.turns.length ? (
          <>
            {chat.turns.length > historyWindow && <button className="history-earlier" onClick={() => setHistoryWindow(count => count + 30)}>Show earlier messages ({chat.turns.length - historyWindow})</button>}
            {chat.turns.slice(-historyWindow).map((turn) => (
            <Turn key={turn.id} chatId={chat.id} projectId={project.id} turn={turn} agent={agentLabel} role={role} fresh={connected && crewFresh} onChoice={connected && !busy && !active && !takeover ? (choice) => { patch({ text: state.text ? state.text + "\n" + choice : choice }); messageInput.current?.focus(); } : undefined} />
          ))}
          </>
        ) : (
          <QuestWelcome className="chat-welcome" character={role} portrait={<GoblinWelcome role={role}/>} title={role==="ceo"?"What should the Goblins work on today?":"What are we building?"}
            context={role==="ceo" || !chat ? undefined : <div className="welcome-project"><Icon name="folder" />{chat.cwd}</div>} />
        )}
        {!chat && !view.reference_id && (
          <div className="new-chat-settings">
            <label>
              Working folder
              <select value={folder?.id ?? ""} disabled={busy} onChange={(event) => {
                patch({ folderId: event.target.value });
                setConfirmed(false);
              }}>
                {!folder && <option value="" disabled>Choose a folder</option>}
                {projects.map((item) => <option key={item.id} value={item.id}>{item.name}</option>)}
              </select>
              <bdi dir="ltr">{folder?.cwd}</bdi>
            </label>
            <label>
              Chat permissions
              <select value={isPlan || isAcp ? permission : "project_write"} disabled={busy} onChange={(event) => {
                const choice = event.target.value;
                setPermission(choice === "project_readonly" ? choice : PERMISSION_MODES.find((mode) => mode.id === choice)?.id ?? "supervised");
                setConfirmed(false);
              }}>
                {isAcp ? PERMISSION_MODES.map((mode) => <option key={mode.id} value={mode.id}>{mode.name}</option>) : <option value="project_write">Project write</option>}
                <option value="project_readonly">Plan (read-only)</option>
              </select>
              <span>{isPlan ? "Read files without changing them" : isAcp ? PERMISSION_MODES.find((mode) => mode.id === permission)?.detail : "Work inside this folder"}</span>
            </label>
            {isAcp && permission === "full_access" && (
              <label className="check">
                <input type="checkbox" disabled={busy} checked={hasConfirmed} onChange={(event) => setConfirmed(event.target.checked)} />
                Allow Full access in this sandboxed chat
              </label>
            )}
          </div>
        )}
      </div>
      <div className="chat-compose">
        <ErrorText>{error}</ErrorText>
        {active?.state === "uncertain" && (
          <p className="callout">
            This conversation needs inspection before another turn.
          </p>
        )}
        {takeover && (
          <p className="callout takeover-notice">
            <Icon name="terminal" />
            <span>
            {takeover.state === "uncertain"
              ? "The terminal handoff needs inspection before queued messages can run."
              : "This conversation is active in its terminal. New messages wait until it safely returns."}
            </span>
          </p>
        )}
        <ErrorText>{lastTakeover?.error}</ErrorText>
        {pendingMessages.length > 0 && <section className="message-queue" aria-label="Queued messages">
          <header><strong>Message queue ({pendingMessages.length})</strong><small>Delivered at a confirmed safe turn boundary.</small></header>
          {pendingMessages.map(item => {
            const draft = editing?.chat === chat?.id && editing?.id === item.id ? editing : null;
            return <article key={item.id} className="queued-message">
              {draft ? <>
                <textarea aria-label="Edit queued message" value={draft.text} onChange={event => setEditing({...draft,text:event.target.value})} disabled={busy}/>
                <button disabled={busy || !connected || !draft.text.trim()} onClick={() => void controlMessage(item,{action:"edit",expected_revision:draft.revision,text:draft.text})}>Save edit</button>
                <button disabled={busy} onClick={() => setEditing(null)}>Discard edit</button>
                {draft.revision !== item.revision && <p className="callout">Another client changed this message. Reopen the edit to reconcile.</p>}
              </> : <>
                <p>{item.text}</p>
                {item.blocked_reason && <small>{item.blocked_reason}</small>}
                <div className="inline-actions">
                  <button disabled={busy || !connected} onClick={() => setEditing({chat:chat!.id,id:item.id,revision:item.revision,text:item.text})}>Edit</button>
                  <button disabled={busy || !connected} onClick={() => void controlMessage(item,{action:"send_next",expected_revision:item.revision})}>Send next</button>
                  <button disabled={busy || !connected} onClick={() => {if(window.confirm("Cancel this pending message?"))void controlMessage(item,{action:"cancel",expected_revision:item.revision});}}>Cancel message</button>
                </div>
              </>}
            </article>;
          })}
        </section>}
        {queueing && <p className="muted small">Queued messages wait for the current turn. Send next changes their order.</p>}
        {steeringResult && <p role="status" className="muted small">{{
          pending: "Waiting for Pi to acknowledge the steering message.",
          accepted: "Pi accepted the steering message.",
          rejected: "Pi rejected the steering message.",
          not_sent: "The turn ended before the steering message was sent.",
          uncertain: "Pi did not confirm what happened to the steering message.",
        }[steeringResult.state]}</p>}
        <div className="composer-box">
        <textarea
          ref={messageInput}
          aria-label="Message"
          value={state.text}
          onChange={(event) => { pendingSelection.current = null; patch({ text: event.target.value }); }}
          onKeyDown={(event) => {
            if (
              event.key === "Enter" &&
              !event.shiftKey &&
              !event.nativeEvent.isComposing
            ) {
              event.preventDefault();
              void submit();
            }
          }}
          placeholder={isNew ? "Describe what you want to build…" : "Reply to your agent…"}
          rows={3}
          disabled={busy}
        />
        <div className="composer-controls">
          {!chat && <select aria-label="Execution target" value={state.target || "auto"}
            onChange={(event) => patch({ target: event.target.value as ExecutionTarget })}>
            <option value="auto">Auto</option>
            <option value="local">Local</option>
            <option value="remote" disabled>Remote · unavailable</option>
            <option value="cloud" disabled>Cloud · unavailable</option>
          </select>}
          <div className="composer-tools" ref={toolsMenu}>
            <button
              className="icon-button composer-plus"
              aria-label="Open project tools"
              aria-expanded={toolsOpen}
              aria-haspopup="menu"
              onClick={() => setToolsOpen((old) => !old)}
            >
              <Icon name="plus" />
            </button>
            {toolsOpen && (
              <div className="composer-menu" role="menu" aria-label="Project tools">
                {(["files", "context", "terminal", "browser", "connections", "board", "verification"] as PaneKind[]).map((kind) => (
                  <button key={kind} role="menuitem" onClick={() => {
                    setToolsOpen(false);
                    if (folder && folder.id !== project.id) openProject(folder.id, kind);
                    else open(kind);
                  }}>
                    <Icon name={PANE_META[kind].icon} />
                    {PANE_META[kind].title}
                  </button>
                ))}
              </div>
            )}
          </div>
          {chat ? <ProviderIdentity name={chat.kind} label={agentLabel}/> : <><ProviderMark name={String(profile?.vendor || profile?.id || "")}/><select
            aria-label="Coding agent"
            value={harness}
            onChange={(event) => {
              patch({ harness: event.target.value });
              if (!isPlan) setPermission("supervised");
              setConfirmed(false);
            }}
            disabled={busy}
          >
            {!harness && !!harnesses.length && <option value="">Select an agent</option>}
            {harnesses.length ? (
              harnesses.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.name || item.label || item.id}
                </option>
              ))
            ) : (
              <option value="">Configure an agent</option>
            )}
          </select></>}
          <button type="button" className="visual-toggle" aria-pressed={state.visual} disabled={busy} title="Ask the agent for validated visual widgets" onClick={() => patch({ visual: !state.visual })}><Icon name="arrange" /> Visual</button>
          <span className="toolbar-spacer" />
          <SpeechControls key={JSON.stringify([project.id,view.reference_id || state.chat_id])} api={api} project={folder?.id ?? project.id} disabled={busy || !connected || !folder} input={messageInput}
            onInsert={words=>{
              const field=messageInput.current;
              if (!field || busy) return;
              const value=field.value;
              const at=field.selectionStart ?? value.length, end=field.selectionEnd ?? at;
              const before=value.slice(0,at),after=value.slice(end);
              const inserted=(before && !/\s$/.test(before)?" ":"")+words+(after && !/^\s/.test(after)?" ":"");
              const next = before + inserted + after;
              pendingSelection.current = {field, value: next, position: at + inserted.length};
              patch({text: next});
            }} />
          {(active && active.state !== "uncertain") ||
          (takeover && takeover.state !== "uncertain") ? (
            <button
              className="stop-button"
              disabled={busy}
              onClick={() => void cancel()}
            >
              <Icon name="stop-circle" />
              Stop
            </button>
          ) : null}
            {steering?.available && active?.id === steering.turn_id && (
              <button type="button" disabled={!connected || busy || !state.text.trim()} onClick={() => void steer()}>
                Send now
              </button>
            )}
            <button
              className="send-button"
              aria-label={queueing ? "Queue message" : "Send message"}
              title={queueing ? "Queue message" : "Send message"}
              disabled={
                !connected ||
                busy ||
                !state.text.trim() ||
                (!chat && !canStart)
              }
              onClick={() => void submit()}
            >
              <Icon name="arrow-up" />
            </button>
        </div>
        </div>
        {/* Contextual tools are available from the plus menu. Avoid duplicate controls. */}
      </div>
    </section>
  );
}
