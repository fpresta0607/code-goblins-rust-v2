import type { ITheme } from "@xterm/xterm";
import type { TerminalSession } from "../terminal-api";
import type { TerminalRowView } from "../ui/terminal/terminal-types";
import type { Project } from "../workspace-api";

export const SHELL_ARGV: readonly string[] = ["bash"];
const OWNER_PREFIX = "terminal-";
const MAX_DIMENSION = 1000;

export type SessionPhase = "starting" | "open" | "uncertain" | "ended";
export type Attachment = { status: "opening" } | { status: "live" } | { status: "watching" } | { status: "detached" } | { status: "refused"; message: string };
export type TerminalLine = { text: string; tone: "muted" | "danger"; canReconnect: boolean } | null;
type Folder = Pick<Project, "name" | "cwd">;

const PHASE_WORDS: Readonly<Record<SessionPhase, string>> = { starting: "starting", open: "running", uncertain: "uncertain", ended: "ended" };

export function ownerTerminalId(uuid: string): string {
  return `${OWNER_PREFIX}${uuid}`;
}

export function isOwnerTerminal(session: Pick<TerminalSession, "id">): boolean {
  return session.id.startsWith(OWNER_PREFIX);
}

export function sessionPhase(session: Pick<TerminalSession, "launch_state" | "address">): SessionPhase {
  switch (session.launch_state) {
    case "queued":
    case "launching":
      return "starting";
    case "running":
      return session.address ? "open" : "starting";
    case "cleanup_pending":
    case "finished":
    case "cancelled":
      return "ended";
    default:
      return "uncertain";
  }
}

export function folderName(cwd: string, projects: readonly Folder[]): string {
  const project = projects.find((candidate) => candidate.cwd === cwd);
  if (project) return project.name;
  return cwd.split(/[\\/]/).filter(Boolean).at(-1) ?? cwd;
}

export function ownerTerminals(sessions: readonly TerminalSession[], projects: readonly Folder[]): TerminalRowView[] {
  const seen = new Map<string, number>();
  return sessions
    .filter((session) => isOwnerTerminal(session) && sessionPhase(session) !== "ended")
    .sort((a, b) => a.created_at_ms - b.created_at_ms || a.id.localeCompare(b.id))
    .map((session) => {
      const folder = folderName(session.cwd, projects);
      const count = (seen.get(folder) ?? 0) + 1;
      seen.set(folder, count);
      return { id: session.id, title: count === 1 ? folder : `${folder} ${count}`, detail: PHASE_WORDS[sessionPhase(session)] };
    });
}

const line = (text: string, tone: "muted" | "danger" = "muted", canReconnect = false): TerminalLine => ({ text, tone, canReconnect });

export function terminalLine(session: TerminalSession | null | undefined, attachment: Attachment, isEngineReachable: boolean): TerminalLine {
  if (attachment.status === "live") return null;
  if (attachment.status === "watching") return line("Watch only");
  if (!isEngineReachable) return line("Engine offline");
  if (session === undefined) return line("Opening terminal");
  if (session === null) return line("Terminal not found");
  switch (sessionPhase(session)) {
    case "ended":
      return session.last_error ? line(session.last_error, "danger") : line("Terminal ended");
    case "uncertain":
      return line("Launch uncertain", "danger");
    case "starting":
      return line(session.queue_reasons[0]?.message ?? "Starting");
    case "open":
      if (attachment.status === "detached") return line("Detached", "muted", true);
      if (attachment.status === "refused") return line(attachment.message, "danger", true);
      return line("Opening terminal");
  }
}

export function terminalSize(proposed: { cols: number; rows: number } | undefined): { cols: number; rows: number } | null {
  if (!proposed || !Number.isFinite(proposed.cols) || !Number.isFinite(proposed.rows)) return null;
  const cols = Math.min(MAX_DIMENSION, Math.floor(proposed.cols));
  const rows = Math.min(MAX_DIMENSION, Math.floor(proposed.rows));
  return cols >= 2 && rows >= 1 ? { cols, rows } : null;
}

export function terminalTheme(readToken: (name: string) => string): ITheme {
  const text = readToken("--color-text");
  const muted = readToken("--color-muted");
  const danger = readToken("--color-danger");
  const working = readToken("--color-working");
  const waiting = readToken("--color-waiting");
  const focus = readToken("--color-focus");
  const compacting = readToken("--color-compacting");
  const action = readToken("--color-action");
  const sunk = readToken("--color-sunk");
  return {
    background: sunk,
    foreground: text,
    cursor: action,
    cursorAccent: sunk,
    selectionBackground: focus,
    selectionForeground: sunk,
    black: muted,
    brightBlack: muted,
    red: danger,
    brightRed: danger,
    green: working,
    brightGreen: working,
    yellow: waiting,
    brightYellow: waiting,
    blue: focus,
    brightBlue: focus,
    magenta: compacting,
    brightMagenta: compacting,
    cyan: action,
    brightCyan: action,
    white: text,
    brightWhite: text,
  };
}
