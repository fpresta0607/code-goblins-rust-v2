import { useEffect, useMemo, useState } from "react";
import { TURN_WINDOW, windowTurns } from "./chat-session";
import { reportedCommands, type AgentCommand } from "./stream-items";
import { readTurnBatch } from "./turn-observation";
import type { ComposerSlash } from "./ui/composer";
import { commandDraft, slashItems, slashQuery } from "./ui/slash-commands";
import { errorMessage } from "./use-polled";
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

/** The newest list of commands the agent reported in the turns the stream shows, newest turn first. Null when none did. */
async function newestCommands(api: WorkspaceClient, chatId: string, turnIds: readonly string[], signal: AbortSignal): Promise<AgentCommand[] | null> {
  for (const turnId of turnIds) {
    const commands = reportedCommands(await readJournal(api, chatId, turnId, signal));
    if (commands) return commands;
  }
  return null;
}

/** The composer's slash menu: while a slash starts the draft, the skills and commands the conversation's agent reported.
 * The journals are read when the owner types a slash and again only when the turns change; a failed read is shown. */
export function useSlashMenu(api: WorkspaceClient, chat: Chat | undefined, draft: string, setDraft: (draft: string) => void): ComposerSlash & { error: string } {
  const query = slashQuery(draft);
  const isWanted = query !== null;
  const turns = chat ? windowTurns(chat.turns, TURN_WINDOW).visible : [];
  const newest = turns.at(-1);
  const turnIds = turns.map((turn) => turn.id).reverse();
  // The list is read again when a turn is added or the newest one changes state, because it may report a new list.
  const key = chat && newest ? `${chat.id}:${turnIds.join(",")}:${newest.state}` : "";
  const [read, setRead] = useState<{ key: string; commands: readonly AgentCommand[]; error: string }>({ key: "", commands: NO_COMMANDS, error: "" });

  useEffect(() => {
    if (!isWanted || !chat || !key || read.key === key) return;
    const controller = new AbortController();
    newestCommands(api, chat.id, turnIds, controller.signal).then(
      (commands) => {
        if (!controller.signal.aborted) setRead({ key, commands: commands ?? NO_COMMANDS, error: "" });
      },
      (error: unknown) => {
        if (!controller.signal.aborted) setRead({ key, commands: NO_COMMANDS, error: errorMessage(error) });
      },
    );
    return () => controller.abort();
    // The key names the chat and its turns, so the read follows it and not each new array of turns.
  }, [api, isWanted, key]);

  const commands = read.key === key ? read.commands : NO_COMMANDS;
  const items = useMemo(() => (query === null ? [] : slashItems(commands, query)), [commands, query]);
  return { items, onPick: (id) => setDraft(commandDraft(id)), error: isWanted && read.key === key ? read.error : "" };
}
