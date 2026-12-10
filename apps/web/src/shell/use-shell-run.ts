import { useMemo } from "react";
import { shellStart } from "../shell-command";
import { createTerminalClient } from "../terminal-api";
import type { Chat } from "../workspace-api";
import { useShell } from "./shell-context";

export function useShellRun(chat: Chat | undefined, anchorId: string | null): ((command: string) => Promise<void>) | undefined {
  const { token, tiles, commandIntents } = useShell();
  const client = useMemo(() => createTerminalClient(token), [token]);
  if (!chat) return undefined;
  const { id, cwd } = chat;
  return async (command) => {
    const scope = `command:${id}`;
    const session = await client.start(shellStart(commandIntents.operation(scope, { cwd, command }), cwd, command));
    commandIntents.complete(scope);
    tiles.open({ kind: "terminal", sessionId: session.id }, anchorId);
  };
}
