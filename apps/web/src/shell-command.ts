import type { TerminalStart } from "./terminal-api";

const MARK = "!";

export function shellCommand(draft: string): string | null {
  const opened = draft.trimStart();
  return opened.startsWith(MARK) ? opened.slice(MARK.length).trim() : null;
}

export function shellStart(id: string, cwd: string, command: string): TerminalStart {
  return { id, cwd, argv: ["bash", "-lc", command] };
}
