import { useRef, useState, useSyncExternalStore } from "react";
import { MAX_ATTACHMENTS, PASTED_FILE_NAME, attachmentNotice, isUnserved, readyIds, roomFor, takable, type AttachmentNotice, type AttachmentStore } from "./chat-attachments";
import type { DraftSource, DraftStore } from "./chat-drafts";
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
  attachments: AttachmentStore;
  intents: OperationIntents;
  runCommand?: (command: string) => Promise<void>;
  onChanged: () => void;
};

/** One conversation's behavior: its draft, sending, the queue and stopping.
 * Every message takes the queue path, so a send is safe while a turn runs. */
export function useChatSession({ api, chat, isConnected, drafts, attachments, intents, runCommand, onChanged }: ChatSessionOptions) {
  const chatId = chat?.id ?? "";
  const draft = useSyncExternalStore(drafts.subscribe, () => drafts.read(chatId));
  const isCommand = useSyncExternalStore(drafts.subscribe, () => drafts.isCommand(chatId));
  const attachedRows = useSyncExternalStore(attachments.subscribe, () => attachments.read(chatId));
  const attachedIds = readyIds(attachedRows);
  const canAttach = useSyncExternalStore(attachments.subscribe, attachments.isServed);
  const [attachmentLine, setAttachmentLine] = useState<AttachmentNotice | null>(null);
  const [isBusy, setIsBusy] = useState(false);
  const [error, setError] = useState("");
  const isInFlight = useRef(false);
  const command = isCommand ? shellCommand(draft) : null;
  const sendNowTurnId = command === null && attachedRows.length === 0 ? sendNowTarget(chat) : null;
  const isSendable = canSend(chat, draft, isConnected, isBusy) && (command === null ? attachedIds !== null : command !== "" && runCommand !== undefined);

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
    const sent = attachedIds ?? [];
    const message = sent.length > 0 ? { text, attachments: sent } : { text };
    void run(async () => {
      await api.enqueueMessage(chat.id, { id: intents.operation(scope, message), ...message });
      intents.complete(scope);
      drafts.write(chat.id, draftAfterSend(drafts.read(chat.id), text));
      attachments.clear(chat.id, sent);
      setAttachmentLine(null);
    });
  };

  const typeInstead = (text: string) => drafts.write(chatId, drafts.read(chatId) + text);

  const attach = (offered: readonly File[], hasFolder: boolean, onRefused?: () => void) => {
    if (!chat || (offered.length === 0 && !hasFolder)) return;
    const { files, notice } = takable(offered, hasFolder);
    const room = roomFor(attachments.read(chat.id), files.length);
    setAttachmentLine(notice ?? (room < files.length ? { text: `${MAX_ATTACHMENTS} files at most`, tone: "muted" } : null));
    if (room === 0) onRefused?.();
    for (const file of files.slice(0, room)) {
      const key = crypto.randomUUID();
      attachments.begin(chat.id, { key, name: file.name, bytes: file.size });
      api.uploadAttachment(chat.id, key, file, file.name).then(
        (attachment) => attachments.settle(chat.id, key, attachment),
        (failure: unknown) => {
          attachments.drop(chat.id, key);
          if (isUnserved(failure)) attachments.markUnserved();
          setAttachmentLine(attachmentNotice(failure));
          onRefused?.();
        },
      );
    }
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
    isCommand,
    setDraft: (text: string, source?: DraftSource) => {
      if (chatId) drafts.write(chatId, text, source);
    },
    send,
    sendNow,
    stop,
    actOnQueued,
    attached: chat && {
      rows: attachedRows,
      notice: attachmentLine,
      canAdd: canAttach,
      onAdd: (files: readonly File[], hasFolder = false) => attach(files, hasFolder),
      onPasteText: (text: string) => attach([new File([text], PASTED_FILE_NAME, { type: "text/plain" })], false, () => typeInstead(text)),
      onRemove: (key: string) => {
        attachments.drop(chat.id, key);
        setAttachmentLine(null);
      },
    },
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
