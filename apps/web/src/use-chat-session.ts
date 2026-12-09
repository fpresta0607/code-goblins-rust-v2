import { useRef, useState, useSyncExternalStore } from "react";
import type { DraftStore } from "./chat-drafts";
import { canSend, draftAfterSend, findActiveTurn, ownerMessages, pendingMessages, sendNowTarget, steerOutcome, stopTarget } from "./chat-session";
import type { OperationIntents } from "./operation-intents";
import { shellCommand } from "./shell-command";
import { errorMessage } from "./use-polled";
import type { Chat, QueuedMessage, WorkspaceClient } from "./workspace-api";

type ChatSessionOptions = {
  api: WorkspaceClient;
  chat: Chat | undefined;
  isConnected: boolean;
  drafts: DraftStore;
  intents: OperationIntents;
  runCommand?: (command: string) => Promise<void>;
  onChanged: () => void;
};

/** One conversation's behavior: its draft, sending, the queue and stopping.
 * Every message takes the queue path, so a send is safe while a turn runs. */
export function useChatSession({ api, chat, isConnected, drafts, intents, runCommand, onChanged }: ChatSessionOptions) {
  const chatId = chat?.id ?? "";
  const draft = useSyncExternalStore(drafts.subscribe, () => drafts.read(chatId));
  const [isBusy, setIsBusy] = useState(false);
  const [error, setError] = useState("");
  const isInFlight = useRef(false);
  const command = shellCommand(draft);
  const sendNowTurnId = command === null ? sendNowTarget(chat) : null;
  const isSendable = canSend(chat, draft, isConnected, isBusy) && (command === null || (command !== "" && runCommand !== undefined));

  const run = async (action: () => Promise<void>) => {
    if (isInFlight.current) return;
    isInFlight.current = true;
    setIsBusy(true);
    setError("");
    try {
      await action();
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      isInFlight.current = false;
      setIsBusy(false);
      onChanged();
    }
  };

  const send = () => {
    if (!chat || !isSendable) return;
    const text = draft.trim();
    if (command !== null && runCommand) {
      void run(async () => {
        await runCommand(command);
        drafts.write(chat.id, draftAfterSend(drafts.read(chat.id), text));
      });
      return;
    }
    const scope = `message:${chat.id}`;
    void run(async () => {
      await api.enqueueMessage(chat.id, { id: intents.operation(scope, { text }), text });
      intents.complete(scope);
      drafts.write(chat.id, draftAfterSend(drafts.read(chat.id), text));
    });
  };

  const sendNow = () => {
    if (!chat || !sendNowTurnId || !isSendable) return;
    const text = draft.trim();
    const scope = `steer:${chat.id}:${sendNowTurnId}`;
    void run(async () => {
      await api.steerTurn(chat.id, sendNowTurnId, { id: intents.operation(scope, { text }), text });
      intents.complete(scope);
      drafts.write(chat.id, draftAfterSend(drafts.read(chat.id), text));
    });
  };

  const stop = () => {
    const target = stopTarget(chat);
    if (!chat || !target) return;
    void run(async () => {
      if (target.kind === "turn") {
        const scope = `cancel-turn:${chat.id}:${target.turnId}`;
        await api.cancelTurn(chat.id, target.turnId, intents.operation(scope, {}));
        intents.complete(scope);
      } else {
        const scope = `cancel-takeover:${chat.id}:${target.operationId}`;
        await api.cancelTakeover(chat.id, target.operationId, intents.operation(scope, {}));
        intents.complete(scope);
      }
    });
  };

  const actOnQueued = (message: QueuedMessage, action: "cancel" | "send_next") => {
    if (!chat) return;
    void run(async () => {
      await api.queueAction(chat.id, message.id, { action, expected_revision: message.revision });
    });
  };

  return {
    draft,
    setDraft: (text: string) => {
      if (chatId) drafts.write(chatId, text);
    },
    send,
    sendNow,
    stop,
    actOnQueued,
    isBusy,
    error,
    history: ownerMessages(chat),
    activeTurn: findActiveTurn(chat),
    queued: pendingMessages(chat),
    sentNow: steerOutcome(chat),
    canSend: isSendable,
    canSendNow: isSendable && sendNowTurnId !== null,
    canStop: isConnected && !isBusy && stopTarget(chat) !== null,
  };
}

export type ChatSession = ReturnType<typeof useChatSession>;
