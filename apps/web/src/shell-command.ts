export const COMMAND_MARK = "!";

export function shellCommand(draft: string): string | null {
  return draft.startsWith(COMMAND_MARK) ? draft.slice(COMMAND_MARK.length).trim() : null;
}
