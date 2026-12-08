import type { IconName } from "./Icon";
import type { PlanStep } from "./ui/stream/plan-card";
import type { WorkingPhase } from "./ui/working-phase.ts";
import { visualParts, type Widget } from "./visual-schema.ts";
import type { ChatEvent, ChatTurn } from "./workspace-api";

export type ToolStatus = "running" | "done" | "failed";
export type ActionItem = { kind: "action"; id: string; icon: IconName; verb: string; target: string; status: ToolStatus; durationMs?: number };
export type ConnectorItem = { kind: "connector"; id: string; server: string; tool: string; status: ToolStatus; durationMs?: number };
export type ToolItem = ActionItem | ConnectorItem;
export type PermissionState = "waiting" | "answered" | "cancelled" | "expired";

export type StreamItem =
  | { kind: "user"; id: string; text: string }
  | { kind: "text"; id: string; text: string }
  | { kind: "artifact"; id: string; widget: Widget }
  | ToolItem
  | { kind: "fold"; id: string; tools: readonly ToolItem[] }
  | { kind: "plan"; id: string; steps: readonly PlanStep[]; hasMoreSteps: boolean }
  | { kind: "permission"; id: string; requestId: string; title: string; state: PermissionState }
  | { kind: "note"; id: string; tone: "muted" | "danger"; text: string }
  | { kind: "unknown"; id: string; eventKind: string; count: number; text: string }
  | { kind: "working"; id: string; phase: WorkingPhase };

export type StreamTurn = Pick<ChatTurn, "id" | "text" | "state" | "error">;
export type StreamBlock = Exclude<StreamItem, ToolItem> | { kind: "tools"; id: string; tools: readonly ToolItem[] };

// A settled turn folds a run of this many finished actions into one line.
export const FOLD_MIN_TOOLS = 3;
const MAX_UNKNOWN_TEXT = 2000;
const ACTIVE_TURN_STATES: readonly string[] = ["queued", "running", "cancelling"];
// Journal kinds that describe the session, not something the goblin did.
const SILENT_KINDS: readonly string[] = ["session", "usage", "context_usage", "acp_capabilities", "configuration", "acp_config_options"];

const TOOL_ROWS: Readonly<Record<string, { icon: IconName; verb: string }>> = {
  read: { icon: "file", verb: "Read" },
  write: { icon: "edit", verb: "Write" },
  edit: { icon: "edit", verb: "Edit" },
  multiedit: { icon: "edit", verb: "Edit" },
  notebookedit: { icon: "edit", verb: "Edit" },
  file_change: { icon: "edit", verb: "Edit" },
  delete: { icon: "trash", verb: "Delete" },
  move: { icon: "next", verb: "Move" },
  bash: { icon: "terminal", verb: "Run" },
  run: { icon: "terminal", verb: "Run" },
  shell: { icon: "terminal", verb: "Run" },
  execute: { icon: "terminal", verb: "Run" },
  command_execution: { icon: "terminal", verb: "Run" },
  grep: { icon: "search", verb: "Search" },
  glob: { icon: "search", verb: "Search" },
  find: { icon: "search", verb: "Search" },
  search: { icon: "search", verb: "Search" },
  ls: { icon: "folder", verb: "List" },
  list: { icon: "folder", verb: "List" },
  fetch: { icon: "globe", verb: "Fetch" },
  webfetch: { icon: "globe", verb: "Fetch" },
  websearch: { icon: "globe", verb: "Search web" },
  web_search: { icon: "globe", verb: "Search web" },
  mcp_tool_call: { icon: "plug", verb: "Call" },
  todowrite: { icon: "task", verb: "Plan" },
};

type ToolDraft = {
  kind: "tool";
  seq: number;
  toolId: string | undefined;
  name: string | undefined;
  text: string | undefined;
  status: ToolStatus;
  startedAtMs: number | undefined;
  durationMs: number | undefined;
};
type Draft =
  | { kind: "text"; seq: number; text: string; isOpen: boolean }
  | ToolDraft
  | { kind: "plan"; seq: number; steps: PlanStep[]; hasMoreSteps: boolean }
  | { kind: "permission"; seq: number; requestId: string; title: string; outcome: "answered" | "cancelled" | undefined }
  | { kind: "note"; seq: number; tone: "muted" | "danger"; text: string }
  | { kind: "unknown"; seq: number; eventKind: string; count: number; text: string };

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function isKind<Kind extends Draft["kind"]>(draft: Draft, kind: Kind): draft is Extract<Draft, { kind: Kind }> {
  return draft.kind === kind;
}

function findLastDraft<Kind extends Draft["kind"]>(
  drafts: readonly Draft[],
  kind: Kind,
  matches: (draft: Extract<Draft, { kind: Kind }>) => boolean = () => true,
): Extract<Draft, { kind: Kind }> | undefined {
  for (let index = drafts.length - 1; index >= 0; index--) {
    const draft = drafts[index];
    if (isKind(draft, kind) && matches(draft)) return draft;
  }
  return undefined;
}

function stringField(data: Record<string, unknown>, key: string): string | undefined {
  const value = data[key];
  return typeof value === "string" && value.length > 0 ? value : undefined;
}

export function formatDuration(durationMs: number): string {
  const seconds = durationMs / 1000;
  if (seconds < 10) return `${seconds.toFixed(1)}s`;
  if (seconds < 60) return `${Math.round(seconds)}s`;
  return `${Math.floor(seconds / 60)}m ${Math.round(seconds % 60)}s`;
}

export function toWords(identifier: string): string {
  const words = identifier.replace(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

type ToolDescription = { kind: "action"; icon: IconName; verb: string; target: string } | { kind: "connector"; server: string; tool: string };

export function describeTool(name: string | undefined, text: string | undefined): ToolDescription {
  const detail = text ?? "";
  if (!name) return { kind: "action", icon: "wrench", verb: "Tool", target: detail };
  const connector = /^mcp__(.+?)__(.+)$/.exec(name);
  if (connector) return { kind: "connector", server: connector[1], tool: toWords(connector[2]) };
  const exact = TOOL_ROWS[name.toLowerCase()];
  if (exact) return { kind: "action", ...exact, target: detail };
  const [firstWord, ...rest] = name.trim().split(/\s+/);
  const leading = TOOL_ROWS[firstWord.toLowerCase()];
  if (leading && rest.length > 0) return { kind: "action", ...leading, target: rest.join(" ") };
  return { kind: "action", icon: "wrench", verb: name, target: detail };
}

function planSteps(data: Record<string, unknown>): PlanStep[] {
  if (!Array.isArray(data.entries)) return [];
  const entries: readonly unknown[] = data.entries;
  const steps: PlanStep[] = [];
  for (const entry of entries) {
    if (!isRecord(entry)) continue;
    const { content, status } = entry;
    if (typeof content !== "string") continue;
    if (status === "completed") steps.push({ label: content, status: "done" });
    else if (status === "in_progress") steps.push({ label: content, status: "current" });
    else if (status === "pending") steps.push({ label: content, status: "pending" });
  }
  return steps;
}

function hasFailed(data: Record<string, unknown>): boolean {
  return data.is_error === true || data.status === "failed" || (typeof data.exit_code === "number" && data.exit_code !== 0);
}

function collectDrafts(events: readonly ChatEvent[]): Draft[] {
  const drafts: Draft[] = [];
  const closeText = () => {
    const last = drafts.at(-1);
    if (last?.kind === "text") last.isOpen = false;
  };
  const findTool = (toolId: string | undefined) => findLastDraft(drafts, "tool", (tool) => tool.status === "running" && tool.toolId === toolId);

  for (const event of events) {
    const text = event.text ?? undefined;
    switch (event.kind) {
      case "text_delta": {
        const last = drafts.at(-1);
        if (last?.kind === "text" && last.isOpen) last.text += text ?? "";
        else drafts.push({ kind: "text", seq: event.seq, text: text ?? "", isOpen: true });
        break;
      }
      case "message": {
        const last = drafts.at(-1);
        if (last?.kind === "text" && last.isOpen) {
          last.text = text ?? "";
          last.isOpen = false;
          break;
        }
        // A provider's final result repeats its last assistant message.
        const previous = findLastDraft(drafts, "text");
        if (previous && previous.text.trim() === (text ?? "").trim()) break;
        closeText();
        drafts.push({ kind: "text", seq: event.seq, text: text ?? "", isOpen: false });
        break;
      }
      case "tool_start":
      case "tool_update":
      case "tool_end": {
        closeText();
        const toolId = stringField(event.data, "id");
        const name = stringField(event.data, "name");
        let tool = event.kind === "tool_start" ? undefined : findTool(toolId);
        if (!tool) {
          tool = {
            kind: "tool",
            seq: event.seq,
            toolId,
            name,
            text,
            status: "running",
            startedAtMs: event.kind === "tool_end" ? undefined : event.created_at_ms,
            durationMs: undefined,
          };
          drafts.push(tool);
        }
        tool.name = name ?? tool.name;
        tool.text = text ?? tool.text;
        if (event.kind === "tool_end") {
          tool.status = hasFailed(event.data) ? "failed" : "done";
          if (tool.startedAtMs !== undefined) tool.durationMs = Math.max(0, event.created_at_ms - tool.startedAtMs);
        }
        break;
      }
      case "agent_plan": {
        const steps = planSteps(event.data);
        const hasMoreSteps = event.data.truncated === true;
        const plan = findLastDraft(drafts, "plan");
        if (plan) {
          plan.steps = steps;
          plan.hasMoreSteps = hasMoreSteps;
        } else {
          closeText();
          drafts.push({ kind: "plan", seq: event.seq, steps, hasMoreSteps });
        }
        break;
      }
      case "permission_requested":
        closeText();
        drafts.push({
          kind: "permission",
          seq: event.seq,
          requestId: stringField(event.data, "id") ?? "",
          title: stringField(event.data, "title") ?? "Permission",
          outcome: undefined,
        });
        break;
      case "permission_response": {
        const requestId = stringField(event.data, "id");
        const request = findLastDraft(drafts, "permission", (permission) => permission.requestId === requestId);
        if (request) request.outcome = event.data.disposition === "selection_prepared" ? "answered" : "cancelled";
        break;
      }
      case "permission_denied":
        closeText();
        drafts.push({ kind: "note", seq: event.seq, tone: "muted", text: text ?? "Permission denied" });
        break;
      case "error":
        closeText();
        drafts.push({ kind: "note", seq: event.seq, tone: "danger", text: text ?? "Error" });
        break;
      default: {
        if (SILENT_KINDS.includes(event.kind)) break;
        const last = drafts.at(-1);
        if (last?.kind === "unknown" && last.eventKind === event.kind) {
          last.count += 1;
          last.text = (last.text + (text ?? "")).slice(0, MAX_UNKNOWN_TEXT);
        } else {
          closeText();
          drafts.push({ kind: "unknown", seq: event.seq, eventKind: event.kind, count: 1, text: (text ?? "").slice(0, MAX_UNKNOWN_TEXT) });
        }
      }
    }
  }
  return drafts;
}

function toolItem(id: string, draft: ToolDraft): ToolItem {
  const description = describeTool(draft.name, draft.text);
  const timing = draft.durationMs === undefined ? {} : { durationMs: draft.durationMs };
  if (description.kind === "connector") return { kind: "connector", id, server: description.server, tool: description.tool, status: draft.status, ...timing };
  return { kind: "action", id, icon: description.icon, verb: description.verb, target: description.target, status: draft.status, ...timing };
}

function textItems(id: string, text: string, isStreaming: boolean): StreamItem[] {
  const items: StreamItem[] = [];
  visualParts(text, isStreaming).forEach((part, index) => {
    const partId = `${id}:${index}`;
    if (part.kind === "markdown" && part.text.trim()) items.push({ kind: "text", id: partId, text: part.text.trim() });
    if (part.kind === "widget") items.push({ kind: "artifact", id: partId, widget: part.widget });
    if (part.kind === "a2ui") items.push({ kind: "note", id: partId, tone: "muted", text: "A2UI surface" });
    if (part.kind === "invalid") items.push({ kind: "note", id: partId, tone: "muted", text: "Unreadable artifact" });
  });
  return items;
}

function foldFinishedRuns(items: readonly StreamItem[]): StreamItem[] {
  const folded: StreamItem[] = [];
  let run: ToolItem[] = [];
  const flush = () => {
    if (run.length >= FOLD_MIN_TOOLS) folded.push({ kind: "fold", id: `${run[0].id}:fold`, tools: run });
    else folded.push(...run);
    run = [];
  };
  for (const item of items) {
    if ((item.kind === "action" || item.kind === "connector") && item.status === "done") run.push(item);
    else {
      flush();
      folded.push(item);
    }
  }
  flush();
  return folded;
}

/** Rows that follow one another read as one tight group, so adjacent tool rows share a block. */
export function streamBlocks(items: readonly StreamItem[]): StreamBlock[] {
  const blocks: StreamBlock[] = [];
  let tools: ToolItem[] = [];
  const flush = () => {
    if (tools.length > 0) blocks.push({ kind: "tools", id: `${tools[0].id}:tools`, tools });
    tools = [];
  };
  for (const item of items) {
    if (item.kind === "action" || item.kind === "connector") tools.push(item);
    else {
      flush();
      blocks.push(item);
    }
  }
  flush();
  return blocks;
}

export function turnWorkingPhase(turnState: string): WorkingPhase | null {
  if (turnState === "running") return { kind: "working", word: "Working" };
  if (turnState === "queued") return { kind: "working", word: "Queued" };
  if (turnState === "cancelling") return { kind: "stopping" };
  return null;
}

export function turnStreamItems(turn: StreamTurn, events: readonly ChatEvent[]): StreamItem[] {
  const isActive = ACTIVE_TURN_STATES.includes(turn.state);
  const drafts = collectDrafts(events);
  const reply: StreamItem[] = [];
  drafts.forEach((draft, index) => {
    const id = `${turn.id}:${draft.seq}`;
    switch (draft.kind) {
      case "text":
        reply.push(...textItems(id, draft.text, isActive && index === drafts.length - 1));
        break;
      case "tool":
        reply.push(toolItem(id, draft));
        break;
      case "plan":
        reply.push({ kind: "plan", id, steps: draft.steps, hasMoreSteps: draft.hasMoreSteps });
        break;
      case "permission":
        reply.push({ kind: "permission", id, requestId: draft.requestId, title: draft.title, state: draft.outcome ?? (isActive ? "waiting" : "expired") });
        break;
      case "note":
        reply.push({ kind: "note", id, tone: draft.tone, text: draft.text });
        break;
      case "unknown":
        reply.push({ kind: "unknown", id, eventKind: draft.eventKind, count: draft.count, text: draft.text });
        break;
    }
  });

  const items: StreamItem[] = [{ kind: "user", id: `${turn.id}:user`, text: turn.text }, ...(isActive ? reply : foldFinishedRuns(reply))];
  const hasNote = (text: string) => reply.some((item) => item.kind === "note" && item.text === text);
  if (turn.state === "failed") {
    const failure = turn.error || "Turn failed";
    if (!hasNote(failure)) items.push({ kind: "note", id: `${turn.id}:failed`, tone: "danger", text: failure });
  }
  if (turn.state === "uncertain") items.push({ kind: "note", id: `${turn.id}:uncertain`, tone: "danger", text: "Ended without a confirmed result" });
  if (turn.state === "cancelled") items.push({ kind: "note", id: `${turn.id}:cancelled`, tone: "muted", text: "Stopped" });
  if (turn.state === "completed" && reply.length === 0) items.push({ kind: "note", id: `${turn.id}:empty`, tone: "muted", text: "No reply recorded" });
  const phase = turnWorkingPhase(turn.state);
  if (phase) items.push({ kind: "working", id: `${turn.id}:working`, phase });
  return items;
}
