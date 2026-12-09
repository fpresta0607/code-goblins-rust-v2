import { useMemo, useState } from "react";
import { createOperationIntents } from "../operation-intents";
import { shellStart } from "../shell-command";
import { createTerminalClient } from "../terminal-api";
import type { Chat } from "../workspace-api";
import { useShell } from "./shell-context";
import { ownerTerminalId } from "./terminal-model";

export function useShellRun(chat: Chat | undefined, anchorId: string | null): ((command: string) => Promise<void>) | undefined {
  const { token, tiles } = useShell();
  const client = useMemo(() => createTerminalClient(token), [token]);
  const [intents] = useState(() => createOperationIntents(() => ownerTerminalId(crypto.randomUUID())));
  if (!chat) return undefined;
  const { id, cwd } = chat;
  return async (command) => {
    const scope = `command:${id}`;
    const session = await client.start(shellStart(intents.operation(scope, { cwd, command }), cwd, command));
    intents.complete(scope);
    tiles.open({ kind: "terminal", sessionId: session.id }, anchorId);
  };
}
