import type { Chat } from "../workspace-api";
import { useShell } from "./shell-context";

export function useShellRun(chat: Chat | undefined, anchorId: string | null): ((command: string) => Promise<void>) | undefined {
  const { api, tiles, commandIntents } = useShell();
  if (!chat) return undefined;
  const { id, cwd } = chat;
  return async (command) => {
    const scope = `command:${id}`;
    const started = await api.runCommand(id, { id: commandIntents.operation(scope, { cwd, command }), command });
    commandIntents.complete(scope);
    tiles.open({ kind: "terminal", sessionId: started.session_id }, anchorId);
  };
}
