import type { GoblinActivity } from "./sprite-layout.ts";

export type WorkingPhase =
  | { kind: "working"; word: string }
  | { kind: "compacting" }
  | { kind: "retrying"; attempt: number; limit: number; reason: string }
  | { kind: "stopping" };

export function workingLineText(phase: WorkingPhase): { word: string; note?: string } {
  switch (phase.kind) {
    case "working":
      return { word: phase.word };
    case "compacting":
      return { word: "Compacting" };
    case "retrying":
      return { word: "Retrying", note: `attempt ${phase.attempt} of ${phase.limit}, ${phase.reason}` };
    case "stopping":
      return { word: "Stopping" };
  }
}

/** The part of a journal event that says what the goblin is doing. */
export type ActivityEvent = { kind: string; data?: Readonly<Record<string, unknown>> };

// A turn state or a working phase that settles the activity whatever the last event was.
// The engine says running and cancelling where the stream says working and stopping.
const STATE_ACTIVITIES: ReadonlyMap<string, GoblinActivity> = new Map([
  ["completed", "done"],
  ["failed", "failed"],
  ["queued", "idle"],
  ["stopping", "idle"],
  ["cancelling", "idle"],
  ["retrying", "idle"],
  ["compacting", "reading"],
]);

// The kind an agent gives a tool, and the tool names of harnesses that give no kind.
const TOOL_ACTIVITIES: ReadonlyMap<string, GoblinActivity> = new Map([
  ["read", "reading"],
  ["edit", "running"],
  ["write", "running"],
  ["multiedit", "running"],
  ["notebookedit", "running"],
  ["file_change", "running"],
  ["delete", "running"],
  ["move", "running"],
  ["execute", "running"],
  ["bash", "running"],
  ["run", "running"],
  ["shell", "running"],
  ["command_execution", "running"],
  ["search", "searching"],
  ["fetch", "searching"],
  ["grep", "searching"],
  ["glob", "searching"],
  ["find", "searching"],
  ["ls", "searching"],
  ["list", "searching"],
  ["webfetch", "searching"],
  ["websearch", "searching"],
  ["web_search", "searching"],
  ["mcp_tool_call", "searching"],
]);

function toolActivity(data: Readonly<Record<string, unknown>>): GoblinActivity {
  for (const key of ["kind", "tool", "name"]) {
    const value = data[key];
    if (typeof value !== "string") continue;
    if (value.startsWith("mcp__")) return "searching";
    const known = TOOL_ACTIVITIES.get(value.trim().split(/\s+/)[0].toLowerCase());
    if (known) return known;
  }
  return "thinking";
}

/**
 * What the working goblin acts out, from the state of its turn (or the phase of its working line)
 * and the latest event the turn journaled. Anything not known here is thinking.
 */
export function goblinActivity(state: string, event?: ActivityEvent): GoblinActivity {
  const settled = STATE_ACTIVITIES.get(state);
  if (settled) return settled;
  switch (event?.kind) {
    case "tool_start":
    case "tool_update":
      return toolActivity(event.data ?? {});
    case "compaction":
      return event.data?.status === "completed" || event.data?.status === "failed" ? "thinking" : "reading";
    case "subagent":
      return "searching";
    case "permission_requested":
      return "waiting";
    case "notice":
      return "idle";
    default:
      return "thinking";
  }
}
