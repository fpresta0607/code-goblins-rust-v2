import type { TerminalStart } from "./terminal-api";

const MARK = "!";

export function shellCommand(draft: string): string | null {
  return draft.startsWith(MARK) ? draft.slice(MARK.length).trim() : null;
}

export function draftWith(draft: string, offered: string): string {
  if (draft) return `${draft}\n${offered}`;
  return shellCommand(offered) === null ? offered : ` ${offered}`;
}

export function shellStart(id: string, cwd: string, command: string): TerminalStart {
  return { id, cwd, argv: ["bash", "-lc", command] };
}
