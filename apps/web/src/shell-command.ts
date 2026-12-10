import type { TerminalStart } from "./terminal-api";

export const COMMAND_MARK = "!";

export function shellCommand(draft: string): string | null {
  return draft.startsWith(COMMAND_MARK) ? draft.slice(COMMAND_MARK.length).trim() : null;
}

export function shellStart(id: string, cwd: string, command: string): TerminalStart {
  return { id, cwd, argv: ["bash", "-lc", command] };
}
