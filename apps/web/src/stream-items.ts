import type { IconName } from "./Icon";
import { diffCounts, diffRows, type DiffRow } from "./line-diff.ts";
import type { GoblinState } from "./ui/goblin-art.ts";
import type { GoblinActivity } from "./ui/sprite-layout.ts";
import type { PlanStep } from "./ui/stream/plan-card";
import { goblinActivity, type WorkingPhase } from "./ui/working-phase.ts";
import { producedPart, visualParts, type ProducedPart } from "./visual-schema.ts";
import type { ChatEvent, ChatTurn } from "./workspace-api";

export type ToolStatus = "running" | "done" | "failed";
export type CallStatus = ToolStatus | "unfinished";
export type Attachment = { icon: IconName; label: string; detail: string };
export type ToolContent =
  | { kind: "text"; text: string }
  | { kind: "diff"; path: string; rows: readonly DiffRow[]; added: number; removed: number }
  | { kind: "terminal"; terminalId: string }
  | { kind: "attachment"; attachment: Attachment };
export type ToolLocation = { path: string; line?: number };
export type ToolDetail = { command?: string; content: readonly ToolContent[]; locations: readonly ToolLocation[]; isTruncated: boolean };
export type ActionItem = { kind: "action"; id: string; icon: IconName; verb: string; target: string; status: CallStatus; durationMs?: number; detail?: ToolDetail };
export type ConnectorItem = { kind: "connector"; id: string; server: string; tool: string; status: CallStatus; durationMs?: number; detail?: ToolDetail };
export type ToolItem = ActionItem | ConnectorItem;
export type PermissionState = "waiting" | "answered" | "cancelled" | "expired";
export type NoticeSeverity = "info" | "warning" | "error";

export type StreamItem =
  | { kind: "report"; id: string; text: string }
  | { kind: "user"; id: string; text: string }
  | { kind: "text"; id: string; text: string }
  | { kind: "thought"; id: string; text: string; attachments: readonly Attachment[]; durationMs?: number; isStreaming: boolean }
  | { kind: "attachment"; id: string; attachment: Attachment }
  | { kind: "file"; id: string; name: string; path: string }
  | { kind: "artifact"; id: string; part: ProducedPart }
  | ToolItem
  | { kind: "fold"; id: string; tools: readonly ToolItem[] }
  | { kind: "plan"; id: string; steps: readonly PlanStep[]; hasMoreSteps: boolean }
  | { kind: "plan-text"; id: string; text: string; path?: string }
  | { kind: "helper"; id: string; name: string; task: string; state: GoblinState }
  | { kind: "permission"; id: string; requestId: string; title: string; state: PermissionState }
  | { kind: "notice"; id: string; severity: NoticeSeverity; title: string; description: string }
  | { kind: "compaction"; id: string; status: ToolStatus; summary: string; error?: string }
  | { kind: "note"; id: string; tone: "muted" | "danger"; text: string }
  | { kind: "unknown"; id: string; eventKind: string; count: number; text: string }
  | { kind: "working"; id: string; phase: WorkingPhase; activity: GoblinActivity };

export type StreamTurn = Pick<ChatTurn, "id" | "text" | "state" | "error" | "owner_report">;
export type StreamBlock = Exclude<StreamItem, ToolItem> | { kind: "tools"; id: string; tools: readonly ToolItem[] };

// A settled turn folds a run of this many finished actions into one line.
export const FOLD_MIN_TOOLS = 3;
const MAX_UNKNOWN_TEXT = 2000;
const WAKE_TURN_PREFIX = "ceo-wake-";
const FILE_ADDRESS = "file:///";
const ACTIVE_TURN_STATES: readonly string[] = ["queued", "running", "cancelling"];
const SILENT_KINDS: readonly string[] = [
  "session",
  "session_info",
  "usage",
  "context_usage",
  "acp_capabilities",
  "configuration",
  "acp_config_options",
  "available_commands",
  "user_delta",
  "user_content",
];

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

const KIND_ROWS: Readonly<Record<string, { icon: IconName; verb: string }>> = {
  read: { icon: "file", verb: "Read" },
  edit: { icon: "edit", verb: "Edit" },
  delete: { icon: "trash", verb: "Delete" },
  move: { icon: "next", verb: "Move" },
  search: { icon: "search", verb: "Search" },
  execute: { icon: "terminal", verb: "Run" },
  think: { icon: "spark", verb: "Think" },
  fetch: { icon: "globe", verb: "Fetch" },
  switch_mode: { icon: "next", verb: "Switch mode" },
};

const HELPER_WORKING_STATES: readonly string[] = ["running", "in_progress", "active", "working", "started"];
const HELPER_DONE_STATES: readonly string[] = ["completed", "complete", "done", "finished", "stopped", "ended"];
const HELPER_FAILED_STATES: readonly string[] = ["failed", "error", "errored"];

type ToolDraft = {
  kind: "tool";
  seq: number;
  toolId: string | undefined;
  name: string | undefined;
  text: string | undefined;
  toolKind: string | undefined;
  tool: string | undefined;
  content: ToolContent[];
  locations: ToolLocation[];
  isTruncated: boolean;
  status: ToolStatus;
  startedAtMs: number | undefined;
  durationMs: number | undefined;
};
type Draft =
  | { kind: "text"; seq: number; text: string; isOpen: boolean }
  | { kind: "thought"; seq: number; text: string; attachments: Attachment[]; startedAtMs: number; endedAtMs: number; isOpen: boolean }
  | { kind: "attachment"; seq: number; attachment: Attachment }
  | { kind: "file"; seq: number; name: string; path: string }
  | ToolDraft
  | { kind: "plan"; seq: number; planId: string; steps: PlanStep[]; hasMoreSteps: boolean; text: string | undefined; path: string | undefined; isRemoved: boolean }
  | { kind: "helper"; seq: number; sessionId: string | undefined; title: string; task: string; state: string | undefined; stopReason: string | undefined }
  | { kind: "permission"; seq: number; requestId: string; title: string; outcome: "answered" | "cancelled" | undefined }
  | { kind: "notice"; seq: number; severity: NoticeSeverity; title: string; description: string }
  | { kind: "compaction"; seq: number; compactionId: string | undefined; status: ToolStatus; summary: string; error: string | undefined }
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

function recordItems(value: unknown): Record<string, unknown>[] {
  if (!Array.isArray(value)) return [];
  const items: readonly unknown[] = value;
  return items.filter(isRecord);
}

export function formatDuration(durationMs: number): string {
  const seconds = durationMs / 1000;
  if (seconds < 10) return `${seconds.toFixed(1)}s`;
  if (seconds < 60) return `${Math.round(seconds)}s`;
  return `${Math.floor(seconds / 60)}m ${Math.round(seconds % 60)}s`;
}

export function toWords(identifier: string): string {
  const words = identifier
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .split(/[\s_.-]+/)
    .filter(Boolean)
    .map((word) => (word.length > 1 && word === word.toUpperCase() && /[A-Z]/.test(word) ? word : word.toLowerCase()))
    .join(" ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

type ToolDescription = { kind: "action"; icon: IconName; verb: string; target: string } | { kind: "connector"; server: string; tool: string };
type ToolHints = { kind?: string; tool?: string; path?: string };

function connectorCall(name: string | undefined): ToolDescription | null {
  const connector = name ? /^mcp__(.+?)__(.+)$/.exec(name) : null;
  return connector ? { kind: "connector", server: connector[1], tool: toWords(connector[2]) } : null;
}

export function describeTool(name: string | undefined, text: string | undefined, hints: ToolHints = {}): ToolDescription {
  const detail = text ?? hints.path ?? "";
  const connector = connectorCall(hints.tool) ?? connectorCall(name);
  if (connector) return connector;
  const kindRow = hints.kind ? KIND_ROWS[hints.kind] : undefined;
  if (!name) return { kind: "action", ...(kindRow ?? { icon: "wrench", verb: "Tool" }), target: detail };
  const title = name.replace(/^`(.*)`$/, "$1");
  const exact = TOOL_ROWS[title.toLowerCase()];
  if (exact) return { kind: "action", ...exact, target: detail };
  const [firstWord, ...rest] = title.trim().split(/\s+/);
  const leading = TOOL_ROWS[firstWord.toLowerCase()];
  if (leading && rest.length > 0) return { kind: "action", ...leading, target: rest.join(" ") };
  if (kindRow) return { kind: "action", ...kindRow, target: hints.path ?? title };
  return { kind: "action", icon: "wrench", verb: title, target: detail };
}

export function helperState(state: string | undefined, isActive: boolean): GoblinState {
  if (state === undefined) return "idle";
  if (HELPER_FAILED_STATES.includes(state)) return "failed";
  if (HELPER_DONE_STATES.includes(state)) return "done";
  return HELPER_WORKING_STATES.includes(state) && isActive ? "working" : "idle";
}

function planSteps(data: Record<string, unknown>): PlanStep[] {
  const steps: PlanStep[] = [];
  for (const entry of recordItems(data.entries)) {
    const { content, status, priority } = entry;
    if (typeof content !== "string") continue;
    const urgency: Pick<PlanStep, "priority"> = priority === "high" || priority === "medium" || priority === "low" ? { priority } : {};
    if (status === "completed") steps.push({ label: content, status: "done", ...urgency });
    else if (status === "in_progress") steps.push({ label: content, status: "current", ...urgency });
    else if (status === "pending") steps.push({ label: content, status: "pending", ...urgency });
  }
  return steps;
}

function hasFailed(data: Record<string, unknown>): boolean {
  return data.is_error === true || data.status === "failed" || (typeof data.exit_code === "number" && data.exit_code !== 0);
}

function describeBlock(block: Record<string, unknown>): Attachment {
  const mimeType = stringField(block, "mime_type") ?? "";
  const uri = stringField(block, "uri");
  switch (block.type) {
    case "image":
      return { icon: "image", label: "Image", detail: mimeType };
    case "audio":
      return { icon: "mic", label: "Audio", detail: mimeType };
    case "resource_link": {
      const label = stringField(block, "title") ?? stringField(block, "name") ?? uri ?? "Link";
      return { icon: "file", label, detail: uri && uri !== label ? uri : mimeType };
    }
    case "resource":
      return { icon: "file", label: uri ?? "Resource", detail: mimeType };
    case "session":
      return { icon: "comment", label: "Helper session", detail: stringField(block, "session_id") ?? "" };
    default:
      return { icon: "question", label: toWords(stringField(block, "kind") ?? "content"), detail: "" };
  }
}

function toolContent(items: readonly Record<string, unknown>[]): ToolContent[] {
  const content: ToolContent[] = [];
  for (const item of items) {
    const text = stringField(item, "text");
    if (item.type === "text") {
      if (text) content.push({ kind: "text", text });
    } else if (item.type === "diff") {
      const path = stringField(item, "path") ?? "";
      const rows = diffRows(typeof item.old_text === "string" ? item.old_text : null, typeof item.new_text === "string" ? item.new_text : "");
      if (path || rows.length > 0) content.push({ kind: "diff", path, rows, ...diffCounts(rows) });
    } else if (item.type === "terminal") {
      content.push({ kind: "terminal", terminalId: stringField(item, "terminal_id") ?? "" });
    } else {
      content.push({ kind: "attachment", attachment: describeBlock(item) });
      if (item.type === "resource" && text) content.push({ kind: "text", text });
    }
  }
  return content;
}

function toolLocations(items: readonly Record<string, unknown>[]): ToolLocation[] {
  return items.flatMap((item) => {
    const path = stringField(item, "path");
    if (!path) return [];
    return [typeof item.line === "number" ? { path, line: item.line } : { path }];
  });
}

function blockText(blocks: unknown): string {
  return recordItems(blocks)
    .flatMap((block) => (block.type === "text" ? [stringField(block, "text") ?? ""] : []))
    .join("\n\n")
    .trim();
}

function compactionStatus(data: Record<string, unknown>): ToolStatus {
  if (data.status === "failed" || stringField(data, "error")) return "failed";
  return data.status === "completed" ? "done" : "running";
}

function noticeSeverity(value: unknown): NoticeSeverity {
  return value === "warning" || value === "error" ? value : "info";
}

function collectDrafts(events: readonly ChatEvent[]): Draft[] {
  const drafts: Draft[] = [];
  const closeProse = (atMs: number) => {
    const last = drafts.at(-1);
    if (last?.kind === "text") last.isOpen = false;
    if (last?.kind === "thought" && last.isOpen) {
      last.isOpen = false;
      last.endedAtMs = atMs;
    }
  };
  const findTool = (toolId: string | undefined) => findLastDraft(drafts, "tool", (tool) => tool.status === "running" && tool.toolId === toolId);
  const openThought = (event: ChatEvent) => {
    const last = drafts.at(-1);
    if (last?.kind === "thought" && last.isOpen) {
      last.endedAtMs = event.created_at_ms;
      return last;
    }
    closeProse(event.created_at_ms);
    const thought: Extract<Draft, { kind: "thought" }> = {
      kind: "thought",
      seq: event.seq,
      text: "",
      attachments: [],
      startedAtMs: event.created_at_ms,
      endedAtMs: event.created_at_ms,
      isOpen: true,
    };
    drafts.push(thought);
    return thought;
  };
  const findCompaction = (event: ChatEvent, isOnlyWhileRunning: boolean) => {
    const compactionId = stringField(event.data, "id");
    const existing = findLastDraft(drafts, "compaction", (compaction) =>
      compactionId === undefined ? compaction.compactionId === undefined && (!isOnlyWhileRunning || compaction.status === "running") : compaction.compactionId === compactionId,
    );
    if (existing) return existing;
    closeProse(event.created_at_ms);
    const compaction: Extract<Draft, { kind: "compaction" }> = { kind: "compaction", seq: event.seq, compactionId, status: "running", summary: "", error: undefined };
    drafts.push(compaction);
    return compaction;
  };

  for (const event of events) {
    const text = event.text ?? undefined;
    const atMs = event.created_at_ms;
    switch (event.kind) {
      case "text_delta": {
        const last = drafts.at(-1);
        if (last?.kind === "text" && last.isOpen) last.text += text ?? "";
        else {
          closeProse(atMs);
          drafts.push({ kind: "text", seq: event.seq, text: text ?? "", isOpen: true });
        }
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
        closeProse(atMs);
        drafts.push({ kind: "text", seq: event.seq, text: text ?? "", isOpen: false });
        break;
      }
      case "thought_delta":
        openThought(event).text += text ?? "";
        break;
      case "thought_content":
        if (isRecord(event.data.block)) openThought(event).attachments.push(describeBlock(event.data.block));
        break;
      case "message_content": {
        closeProse(atMs);
        const block = event.data.block;
        if (!isRecord(block)) break;
        const file = linkedFile(block);
        drafts.push(file ? { kind: "file", seq: event.seq, ...file } : { kind: "attachment", seq: event.seq, attachment: describeBlock(block) });
        break;
      }
      case "tool_start":
      case "tool_update":
      case "tool_end": {
        closeProse(atMs);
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
            toolKind: undefined,
            tool: undefined,
            content: [],
            locations: [],
            isTruncated: false,
            status: "running",
            startedAtMs: event.kind === "tool_end" ? undefined : atMs,
            durationMs: undefined,
          };
          drafts.push(tool);
        }
        tool.name = name ?? tool.name;
        tool.text = text ?? tool.text;
        tool.toolKind = stringField(event.data, "kind") ?? tool.toolKind;
        tool.tool = stringField(event.data, "tool") ?? tool.tool;
        if (Array.isArray(event.data.content)) {
          tool.content = toolContent(recordItems(event.data.content));
          tool.isTruncated = event.data.truncated === true;
        }
        if (Array.isArray(event.data.locations)) tool.locations = toolLocations(recordItems(event.data.locations));
        if (event.kind === "tool_end") {
          tool.status = hasFailed(event.data) ? "failed" : "done";
          if (tool.startedAtMs !== undefined) tool.durationMs = Math.max(0, atMs - tool.startedAtMs);
        }
        break;
      }
      case "agent_plan":
      case "agent_plan_update": {
        const planId = stringField(event.data, "plan_id") ?? "";
        let plan = findLastDraft(drafts, "plan", (candidate) => candidate.planId === planId && !candidate.isRemoved);
        if (!plan) {
          closeProse(atMs);
          plan = { kind: "plan", seq: event.seq, planId, steps: [], hasMoreSteps: false, text: undefined, path: undefined, isRemoved: false };
          drafts.push(plan);
        }
        plan.path = stringField(event.data, "path") ?? plan.path;
        if (event.data.format === "markdown") {
          plan.text = stringField(event.data, "content") ?? "";
          plan.steps = [];
          plan.hasMoreSteps = event.data.truncated === true;
        } else {
          plan.steps = planSteps(event.data);
          plan.hasMoreSteps = event.data.truncated === true;
          plan.text = undefined;
        }
        break;
      }
      case "agent_plan_removed": {
        const planId = stringField(event.data, "plan_id") ?? "";
        const plan = findLastDraft(drafts, "plan", (candidate) => candidate.planId === planId && !candidate.isRemoved);
        if (plan) plan.isRemoved = true;
        break;
      }
      case "subagent": {
        const sessionId = stringField(event.data, "session_id");
        let helper = findLastDraft(drafts, "helper", (candidate) => candidate.sessionId === sessionId);
        if (!helper) {
          closeProse(atMs);
          helper = { kind: "helper", seq: event.seq, sessionId, title: "Helper", task: "", state: undefined, stopReason: undefined };
          drafts.push(helper);
        }
        helper.title = stringField(event.data, "title") ?? helper.title;
        helper.task = stringField(event.data, "description") ?? helper.task;
        helper.state = stringField(event.data, "state") ?? helper.state;
        helper.stopReason = stringField(event.data, "stop_reason") ?? helper.stopReason;
        break;
      }
      case "notice":
        closeProse(atMs);
        drafts.push({
          kind: "notice",
          seq: event.seq,
          severity: noticeSeverity(event.data.severity),
          title: stringField(event.data, "title") ?? "",
          description: stringField(event.data, "description") ?? "",
        });
        break;
      case "compaction": {
        const compaction = findCompaction(event, true);
        compaction.status = compactionStatus(event.data);
        compaction.error = stringField(event.data, "error") ?? compaction.error;
        compaction.summary = blockText(event.data.summary) || compaction.summary;
        break;
      }
      case "compaction_summary_delta":
        findCompaction(event, false).summary += text ?? "";
        break;
      case "current_mode": {
        const modeId = stringField(event.data, "mode_id");
        if (!modeId) break;
        closeProse(atMs);
        drafts.push({ kind: "note", seq: event.seq, tone: "muted", text: `Mode: ${toWords(modeId)}` });
        break;
      }
      case "permission_requested":
        closeProse(atMs);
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
        closeProse(atMs);
        drafts.push({ kind: "note", seq: event.seq, tone: "muted", text: text ?? "Permission denied" });
        break;
      case "error":
        closeProse(atMs);
        drafts.push({ kind: "note", seq: event.seq, tone: "danger", text: text ?? "Error" });
        break;
      default: {
        if (SILENT_KINDS.includes(event.kind)) break;
        const eventKind = event.kind === "unhandled_update" ? (stringField(event.data, "kind") ?? event.kind) : event.kind;
        const last = drafts.at(-1);
        if (last?.kind === "unknown" && last.eventKind === eventKind) {
          last.count += 1;
          last.text = (last.text + (text ?? "")).slice(0, MAX_UNKNOWN_TEXT);
        } else {
          closeProse(atMs);
          drafts.push({ kind: "unknown", seq: event.seq, eventKind, count: 1, text: (text ?? "").slice(0, MAX_UNKNOWN_TEXT) });
        }
      }
    }
  }
  return drafts;
}

function toolItem(id: string, draft: ToolDraft, isTurnActive: boolean): ToolItem {
  const description = describeTool(draft.name, draft.text, { kind: draft.toolKind, tool: draft.tool, path: draft.locations.at(0)?.path });
  const status: CallStatus = draft.status === "running" && !isTurnActive ? "unfinished" : draft.status;
  const timing = draft.durationMs === undefined ? {} : { durationMs: draft.durationMs };
  const isCommand = description.kind === "action" && description.icon === "terminal" && description.target !== "";
  const hasDetail = draft.content.length > 0 || draft.locations.length > 1;
  const detail: { detail?: ToolDetail } = hasDetail
    ? { detail: { ...(isCommand ? { command: description.target } : {}), content: draft.content, locations: draft.locations, isTruncated: draft.isTruncated } }
    : {};
  if (description.kind === "connector") return { kind: "connector", id, server: description.server, tool: description.tool, status, ...timing, ...detail };
  return { kind: "action", id, icon: description.icon, verb: description.verb, target: description.target, status, ...timing, ...detail };
}

function textItems(id: string, text: string, isStreaming: boolean): StreamItem[] {
  const items: StreamItem[] = [];
  visualParts(text, isStreaming).forEach((part, index) => {
    const partId = `${id}:${index}`;
    const produced = producedPart(part);
    if (part.kind === "markdown" && part.text.trim()) items.push({ kind: "text", id: partId, text: part.text.trim() });
    if (produced) items.push({ kind: "artifact", id: partId, part: produced });
  });
  return items;
}

function linkedFile(block: Record<string, unknown>): { name: string; path: string } | null {
  const uri = stringField(block, "uri");
  if (block.type !== "resource_link" || !uri?.startsWith(FILE_ADDRESS)) return null;
  try {
    const path = decodeURIComponent(uri.slice(FILE_ADDRESS.length - 1));
    return { name: stringField(block, "title") ?? stringField(block, "name") ?? path.slice(path.lastIndexOf("/") + 1), path };
  } catch {
    return null;
  }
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

function activityPhase(turnState: string, drafts: readonly Draft[], step: string | null): WorkingPhase | null {
  const phase = turnWorkingPhase(turnState);
  if (turnState !== "running") return phase;
  if (drafts.some((draft) => draft.kind === "compaction" && draft.status === "running")) return { kind: "compacting" };
  if (step) return { kind: "working", word: step };
  const last = drafts.at(-1);
  return last?.kind === "thought" && last.isOpen ? { kind: "working", word: "Thinking" } : phase;
}

export type FinishedMessage = { text: string; finishedAtMs: number };

export function finishedMessage(turn: Pick<StreamTurn, "state">, items: readonly StreamItem[], events: readonly ChatEvent[]): FinishedMessage | null {
  const lastEvent = events.at(-1);
  const text = items.flatMap((item) => (item.kind === "text" || item.kind === "report" ? [item.text] : [])).join("\n\n");
  return turn.state === "completed" && lastEvent && text ? { text, finishedAtMs: lastEvent.created_at_ms } : null;
}

export function turnStreamItems(turn: StreamTurn, events: readonly ChatEvent[], step: string | null = null): StreamItem[] {
  const isActive = ACTIVE_TURN_STATES.includes(turn.state);
  const drafts = collectDrafts(events);
  const reply: StreamItem[] = [];
  drafts.forEach((draft, index) => {
    const id = `${turn.id}:${draft.seq}`;
    const isLast = index === drafts.length - 1;
    switch (draft.kind) {
      case "text":
        reply.push(...textItems(id, draft.text, isActive && isLast));
        break;
      case "thought": {
        const isStreaming = isActive && isLast && draft.isOpen;
        const durationMs = draft.endedAtMs - draft.startedAtMs;
        reply.push({ kind: "thought", id, text: draft.text.trim(), attachments: draft.attachments, ...(!isStreaming && durationMs > 0 ? { durationMs } : {}), isStreaming });
        break;
      }
      case "attachment":
        reply.push({ kind: "attachment", id, attachment: draft.attachment });
        break;
      case "file":
        reply.push({ kind: "file", id, name: draft.name, path: draft.path });
        break;
      case "tool":
        reply.push(toolItem(id, draft, isActive));
        break;
      case "plan":
        if (draft.isRemoved) reply.push({ kind: "note", id, tone: "muted", text: "Plan removed" });
        else if (draft.text !== undefined) reply.push({ kind: "plan-text", id, text: draft.text, ...(draft.path ? { path: draft.path } : {}) });
        else reply.push({ kind: "plan", id, steps: draft.steps, hasMoreSteps: draft.hasMoreSteps });
        break;
      case "helper":
        reply.push({ kind: "helper", id, name: draft.title, task: draft.task, state: helperState(draft.state, isActive) });
        break;
      case "permission":
        reply.push({ kind: "permission", id, requestId: draft.requestId, title: draft.title, state: draft.outcome ?? (isActive ? "waiting" : "expired") });
        break;
      case "notice":
        reply.push({ kind: "notice", id, severity: draft.severity, title: draft.title, description: draft.description });
        break;
      case "compaction":
        reply.push({ kind: "compaction", id, status: draft.status, summary: draft.summary.trim(), ...(draft.error ? { error: draft.error } : {}) });
        break;
      case "note":
        reply.push({ kind: "note", id, tone: draft.tone, text: draft.text });
        break;
      case "unknown":
        reply.push({ kind: "unknown", id, eventKind: draft.eventKind, count: draft.count, text: draft.text });
        break;
    }
  });

  const opening: StreamItem = turn.id.startsWith(WAKE_TURN_PREFIX)
    ? turn.owner_report
      ? { kind: "report", id: `${turn.id}:wake`, text: turn.owner_report }
      : { kind: "note", id: `${turn.id}:wake`, tone: "muted", text: "Wake report" }
    : { kind: "user", id: `${turn.id}:user`, text: turn.text };
  const items: StreamItem[] = [opening, ...(isActive ? reply : foldFinishedRuns(reply))];
  const hasNote = (text: string) => reply.some((item) => item.kind === "note" && item.text === text);
  if (turn.state === "failed") {
    const failure = turn.error || "Turn failed";
    if (!hasNote(failure)) items.push({ kind: "note", id: `${turn.id}:failed`, tone: "danger", text: failure });
  }
  if (turn.state === "uncertain") items.push({ kind: "note", id: `${turn.id}:uncertain`, tone: "danger", text: "Ended without a confirmed result" });
  if (turn.state === "cancelled") items.push({ kind: "note", id: `${turn.id}:cancelled`, tone: "muted", text: "Stopped" });
  if (turn.state === "completed" && opening.kind !== "report" && reply.length === 0) items.push({ kind: "note", id: `${turn.id}:empty`, tone: "muted", text: "No reply recorded" });
  const phase = activityPhase(turn.state, drafts, step);
  if (phase) items.push({ kind: "working", id: `${turn.id}:working`, phase, activity: goblinActivity(turn.state, events.at(-1)) });
  return items;
}

export type AgentCommand = { name: string; description: string; inputHint: string };

export function reportedCommands(events: readonly ChatEvent[]): AgentCommand[] | null {
  for (let index = events.length - 1; index >= 0; index--) {
    const event = events[index];
    if (event.kind !== "available_commands") continue;
    return recordItems(event.data.commands).flatMap((command) => {
      const name = stringField(command, "name");
      return name ? [{ name, description: stringField(command, "description") ?? "", inputHint: stringField(command, "input_hint") ?? "" }] : [];
    });
  }
  return null;
}
