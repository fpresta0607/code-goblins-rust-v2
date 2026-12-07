import { useEffect, useRef, useState } from "react";
import { VisualMessage } from "./visual-message";
import { SavedDrafts } from "./saved-drafts";
import { visualInstruction } from "../visual-schema";
import { assistantText } from "../chat-text";
import { Icon } from "../Icon";
import { GoblinPortrait, GoblinWelcome } from "../GoblinArt";
import { PANE_META, type PaneKind } from "../workspace-layout";
import {
  activeTurn,
  message,
  uniqueId,
  useViewState,
  useWorkspace,
} from "../workspace-state";
import type { ChatEvent, ChatTurn, ExecutionTarget, RouteSelection } from "../workspace-api";
import {
  ErrorText,
  IconButton,
  Status,
  Toolbar,
  type PaneProps,
} from "./shared";

function Turn({ chatId, turn, agent, onChoice }: { chatId: string; turn: ChatTurn; agent: string; onChoice?: (text: string) => void }) {
  const { api, open } = useWorkspace();
  const [events, setEvents] = useState<ChatEvent[]>([]);
  const [error, setError] = useState("");
  const stage = useRef(turn.state);
  stage.current = turn.state;
  useEffect(() => {
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    let cursor = 0;
    setEvents([]);
    setError("");
    const read = async () => {
      try {
        const additions: ChatEvent[] = [];
        for (let page = 0; page < 8; page += 1) {
          const rows = await api.turnEvents(
            chatId,
            turn.id,
            cursor,
            controller.signal,
          );
          for (const event of rows)
            if (event.seq > cursor) {
              additions.push(event);
              cursor = event.seq;
            }
          if (rows.length < 500) break;
        }
        if (controller.signal.aborted) return;
        if (additions.length) setEvents((old) => [...old, ...additions]);
        setError("");
      } catch (error) {
        if (!controller.signal.aborted) setError(message(error));
      }
      if (!controller.signal.aborted)
        timer = setTimeout(
          () => void read(),
          ["queued", "running", "cancelling"].includes(stage.current)
            ? 800
            : 5000,
        );
    };
    void read();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [api, chatId, turn.id]);
  const text = assistantText(events);
  const tools = events.filter((event) =>
    ["tool_start", "tool_end", "permission_denied", "error"].includes(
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
          <GoblinPortrait motion={turn.state === "running" ? "working" : turn.state === "queued" ? "waiting" : turn.state === "uncertain" ? "attention" : undefined} />
          <strong>{agent}</strong>
          <Status value={turn.state} />
        </div>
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
          <VisualMessage text={text} streaming={["queued", "running", "cancelling"].includes(turn.state)} onChoice={onChoice} />
        ) : ["queued", "running"].includes(turn.state) ? (
          <p className="muted thinking">
            <span />
            {turn.state === "queued" ? "Waiting for capacity…" : "Working…"}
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
    connected,
    refresh,
    notify,
    operation,
    completeOperation,
    open,
  } = useWorkspace();
  const [state, patch] = useViewState(view.view_id, {
    text: "",
    visual: false,
    chat_id: uniqueId("chat"),
    harness: "",
    model: "",
    auth: "",
    target: "auto" as ExecutionTarget,
    mcp: [] as string[],
  });
  const chat = chats.find(
    (chat) => chat.id === (view.reference_id || state.chat_id),
  );
  const projectChats = chats.filter((chat) => chat.cwd === project.cwd);
  const harnesses =
    catalog?.document.harnesses.filter(
      (item) =>
        item.enabled === true &&
        Array.isArray(item.capabilities) &&
        item.capabilities.includes("structured_chat"),
    ) || [];
  const harness = state.harness || harnesses[0]?.id || "";
  const active = activeTurn(chat);
  const takeover = chat?.takeovers?.find((item) =>
    ["queued", "running", "cancelling", "uncertain"].includes(item.state),
  );
  const lastTakeover = takeover || chat?.takeovers?.at(-1);
  const canTakeover =
    !!chat?.turns.at(-1)?.provider_session_id && !active && !takeover;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [options, setOptions] = useState(false);
  const [draftsOpen, setDraftsOpen] = useState(false);
  const [toolsOpen, setToolsOpen] = useState(false);
  const toolsMenu = useRef<HTMLDivElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const messageInput = useRef<HTMLTextAreaElement>(null);
  const profile = harnesses.find((item) => item.id === harness);
  const isNew = !chat?.turns.length;
  const agentLabel = chat
    ? ({ claude_code: "Claude Code", codex: "Codex", pi: "Pi" }[chat.kind] || chat.kind)
    : String(profile?.name || profile?.label || "Agent");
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
      busy ||
      active ||
      takeover ||
      !state.text.trim() ||
      !harness
    )
      return;
    const draft = state.text.trim();
    const text = state.visual ? visualInstruction(draft) : draft;
    setBusy(true);
    setError("");
    try {
      const current =
        chat ||
        (await api.createChat({
          id: state.chat_id,
          title: draft.slice(0, 70),
          project_id: project.id,
          selection,
          execution_target: state.target || "auto",
          ...(state.model.trim() ? { model: state.model.trim() } : {}),
        }));
      bind(current.id, current.title || "Chat");
      const scope = `turn:${current.id}`;
      const id = operation(scope, { text });
      await api.sendTurn(current.id, { id, text });
      completeOperation(scope);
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
      setBusy(false);
    }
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
      className={`pane chat-pane ${isNew ? "is-new" : "has-conversation"}`}
      aria-label={chat?.title ? `Chat: ${chat.title}` : "New chat"}
    >
      <Toolbar>
        <select
          aria-label="Chat conversation"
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
      {options && (
        <div className="routing-options">
          <label>
            Model
            <input
              value={state.model}
              onChange={(event) => patch({ model: event.target.value })}
              placeholder="Harness default"
              disabled={!!chat}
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
          <button onClick={() => open("connections")}>
            Manage connections
          </button>
        </div>
      )}
      <div className="chat-messages" ref={scroll}>
        {chat?.turns.length ? (
          chat.turns.map((turn) => (
            <Turn key={turn.id} chatId={chat.id} turn={turn} agent={agentLabel} onChoice={connected && !busy && !active && !takeover ? (choice) => { patch({ text: state.text ? state.text + "\n" + choice : choice }); messageInput.current?.focus(); } : undefined} />
          ))
        ) : (
          <div className="chat-welcome">
            <GoblinWelcome />
            <div className="welcome-project"><Icon name="folder" />{project.name}</div>
            <h2>What are we building?</h2>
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
              ? "The terminal handoff needs inspection before another turn."
              : "This conversation is active in its terminal. Finish that session before sending another chat turn."}
            </span>
          </p>
        )}
        <ErrorText>{lastTakeover?.error}</ErrorText>
        <div className="composer-box">
        <textarea
          ref={messageInput}
          aria-label="Message"
          value={state.text}
          onChange={(event) => patch({ text: event.target.value })}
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
                <span>Open beside your conversation</span>
                {(["files", "context", "terminal", "browser", "board", "verification"] as PaneKind[]).map((kind) => (
                  <button key={kind} role="menuitem" onClick={() => {
                    setToolsOpen(false);
                    open(kind);
                  }}>
                    <Icon name={PANE_META[kind].icon} />
                    {PANE_META[kind].title}
                  </button>
                ))}
              </div>
            )}
          </div>
          <select
            aria-label="Coding agent"
            value={
              chat
                ? harnesses.find((item) => item.vendor === chat.kind)?.id ||
                  harness
                : harness
            }
            onChange={(event) => patch({ harness: event.target.value })}
            disabled={!!chat || busy}
          >
            {harnesses.length ? (
              harnesses.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.name || item.label || item.id}
                </option>
              ))
            ) : (
              <option value="">Configure an agent</option>
            )}
          </select>
          <button type="button" aria-expanded={draftsOpen} disabled={busy} onClick={()=>setDraftsOpen(v=>!v)}>Drafts</button>
          <button type="button" className="visual-toggle" aria-pressed={state.visual} disabled={busy} title="Ask the agent for validated visual widgets" onClick={() => patch({ visual: !state.visual })}><Icon name="arrange" /> Visual</button>
          <span className="toolbar-spacer" />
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
          ) : (
            <button
              className="send-button"
              aria-label="Send message"
              disabled={
                !connected ||
                busy ||
                !!active ||
                !!takeover ||
                !state.text.trim() ||
                !harness
              }
              onClick={() => void submit()}
            >
              <Icon name="arrow-up" />
            </button>
          )}
        </div>
        </div>
        {draftsOpen && <SavedDrafts key={project.id+":"+view.view_id} projectId={project.id} slotId={view.view_id} text={state.text} disabled={busy} onRestore={text=>{patch({text});messageInput.current?.focus()}} />}
        {isNew ? (
          <div className="chat-quick-actions">
            <button onClick={() => open("files")}><Icon name="folder" />Browse files</button>
            <button onClick={() => open("board")}><Icon name="task" />Plan a task</button>
            <button onClick={() => open("terminal")}><Icon name="terminal" />Open terminal</button>
          </div>
        ) : (
          <div className="composer-hint">Enter to send<span>Shift + Enter for a new line</span></div>
        )}
      </div>
    </section>
  );
}
