import { useEffect, useMemo, useState } from "react";
import { TURN_WINDOW, windowTurns } from "./chat-session";
import { reportedCommands, type AgentCommand } from "./stream-items";
import { readTurnBatch } from "./turn-observation";
import type { ComposerSlash } from "./ui/composer";
import { commandDraft, slashItems, slashQuery } from "./ui/slash-commands";
import { errorMessage } from "./use-polled";
import { useTurnObservation } from "./use-turn-observation";
import type { Chat, ChatEvent, WorkspaceClient } from "./workspace-api";

const NO_COMMANDS: readonly AgentCommand[] = [];

async function readJournal(api: WorkspaceClient, chatId: string, turnId: string, signal: AbortSignal): Promise<ChatEvent[]> {
  const events: ChatEvent[] = [];
  let cursor = 0;
  for (;;) {
    const batch = await readTurnBatch(turnId, cursor, (after) => api.turnEvents(chatId, turnId, after, signal));
    events.push(...batch.events);
    cursor = batch.cursor;
    if (batch.caughtUp) return events;
  }
}

async function newestCommands(api: WorkspaceClient, chatId: string, turnIds: readonly string[], signal: AbortSignal): Promise<AgentCommand[] | null> {
  for (const turnId of turnIds) {
    const commands = reportedCommands(await readJournal(api, chatId, turnId, signal));
    if (commands) return commands;
  }
  return null;
}

export function useSlashMenu(api: WorkspaceClient, chat: Chat | undefined, draft: string, setDraft: (draft: string) => void): ComposerSlash & { error: string } {
  const query = slashQuery(draft);
  const isWanted = query !== null;
  const turns = chat ? windowTurns(chat.turns, TURN_WINDOW).visible : [];
  const newest = turns.at(-1) ?? null;
  const live = useTurnObservation(api, chat?.id ?? "", isWanted ? newest : null);
  const liveCommands = reportedCommands(live.events);
  const settledTurnIds = turns.slice(0, -1).map((turn) => turn.id).reverse();
  const settledKey = chat && settledTurnIds.length > 0 ? `${chat.id}:${settledTurnIds.join(",")}` : "";
  const isSettledReadWanted = isWanted && liveCommands === null && settledKey !== "";
  const [settled, setSettled] = useState<{ key: string; commands: readonly AgentCommand[] | null; error: string }>({ key: "", commands: null, error: "" });

  useEffect(() => {
    if (!isSettledReadWanted || !chat || settled.key === settledKey) return;
    const controller = new AbortController();
    newestCommands(api, chat.id, settledTurnIds, controller.signal).then(
      (commands) => {
        if (!controller.signal.aborted) setSettled({ key: settledKey, commands, error: "" });
      },
      (error: unknown) => {
        if (!controller.signal.aborted) setSettled({ key: settledKey, commands: null, error: errorMessage(error) });
      },
    );
    return () => controller.abort();
  }, [api, isSettledReadWanted, settledKey]);

  const settledRead = settled.key === settledKey ? settled : null;
  const commands = liveCommands ?? settledRead?.commands ?? NO_COMMANDS;
  const items = useMemo(() => (query === null ? [] : slashItems(commands, query)), [commands, query]);
  return { items, onPick: (id) => setDraft(commandDraft(id)), error: isWanted ? live.error || settledRead?.error || "" : "" };
}
