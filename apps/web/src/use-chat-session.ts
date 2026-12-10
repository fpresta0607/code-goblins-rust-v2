import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { MAX_ATTACHMENTS, PASTED_FILE_NAME, attachmentNotice, folderFiles, isUnserved, readyIds, roomFor, takable, type AttachmentNotice, type AttachmentStore, type FolderEntry, type NamedFile } from "./chat-attachments";
import type { DraftSource, DraftStore } from "./chat-drafts";
import { canSend, draftAfterSend, findActiveTurn, ownerMessages, pendingMessages, queueLine, sendNowTarget, steerOutcome, stopTarget } from "./chat-session";
import { ApiError } from "./client";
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
  const edits = useSyncExternalStore(drafts.subscribe, () => drafts.readEdits(chatId));
  const isInFlight = useRef(false);
  const command = isCommand ? shellCommand(draft) : null;
  const queued = pendingMessages(chat);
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
  const keepInDraft = (text: string) => {
    const current = drafts.read(chatId);
    drafts.write(chatId, current.trim() === "" ? text : `${current}\n${text}`);
  };
  const closeEdit = (id: string) => drafts.writeEdit(chatId, id, null);

  const isLoaded = chat !== undefined;
  const pendingIds = queued.map((message) => message.id).join("\n");
  useEffect(() => {
    if (!isLoaded) return;
    const waiting = pendingIds.split("\n");
    const orphans = [...edits.keys()].filter((id) => !waiting.includes(id));
    for (const id of orphans) {
      const edit = drafts.readEdits(chatId).get(id);
      if (!edit) continue;
      keepInDraft(edit.text);
      closeEdit(id);
      setError("The message left the queue on another screen; your edit is in the field below");
    }
  }, [isLoaded, pendingIds, edits]);

  const upload = (named: readonly NamedFile[], onRefused?: () => void) => {
    if (!chat) return;
    for (const { file, name } of named) {
      const key = crypto.randomUUID();
      attachments.begin(chat.id, { key, name, bytes: file.size });
      api.uploadAttachment(chat.id, key, file, name).then(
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

  const attach = (offered: readonly File[], onRefused?: () => void) => {
    if (!chat || offered.length === 0) return;
    const { files, notice } = takable(offered);
    const room = roomFor(attachments.read(chat.id), files.length);
    setAttachmentLine(notice ?? (room < files.length ? { text: `${MAX_ATTACHMENTS} files at most`, tone: "muted" } : null));
    if (room === 0) onRefused?.();
    upload(
      files.slice(0, room).map((file) => ({ file, name: file.name })),
      onRefused,
    );
  };

  const attachFolders = async (folders: readonly FolderEntry[]) => {
    for (const folder of folders) {
      const room = MAX_ATTACHMENTS - attachments.read(chatId).length;
      const read = room === 0 ? { files: [], refusal: `${MAX_ATTACHMENTS} files at most` } : await folderFiles(folder, room);
      setAttachmentLine(read.refusal === null ? null : { text: `Not added: ${read.refusal}`, tone: "danger" });
      upload(read.files);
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

  /** Saves an edit only over the revision it was made from. When the message
   * changed on another screen meanwhile, the words move to the composer and
   * nothing is sent. */
  const saveEdit = (message: QueuedMessage) => {
    const edit = edits.get(message.id);
    const text = edit?.text.trim();
    if (!chat || !edit || !text) return;
    void run(async () => {
      try {
        await api.queueAction(chat.id, message.id, { action: "edit", expected_revision: edit.revision, text });
      } catch (failure) {
        if (!(failure instanceof ApiError && failure.status === 409)) throw failure;
        keepInDraft(text);
        throw new Error("Not saved because the message changed on another screen; your words are in the field below");
      } finally {
        closeEdit(message.id);
      }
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
    editOf: (message: QueuedMessage) => edits.get(message.id)?.text,
    editQueued: (message: QueuedMessage, text: string | null) => {
      if (text === null) closeEdit(message.id);
      else drafts.writeEdit(chatId, message.id, { text, revision: edits.get(message.id)?.revision ?? message.revision });
    },
    saveEdit,
    attached: chat && {
      rows: attachedRows,
      notice: attachmentLine,
      canAdd: canAttach,
      onAdd: (files: readonly File[], folders: readonly FolderEntry[] = []) => {
        attach(files);
        if (folders.length > 0) attachFolders(folders).catch(() => setAttachmentLine({ text: "Not added: the folder could not be read", tone: "danger" }));
      },
      onPasteText: (text: string) => attach([new File([text], PASTED_FILE_NAME, { type: "text/plain" })], () => typeInstead(text)),
      onRemove: (key: string) => {
        attachments.drop(chat.id, key);
        setAttachmentLine(null);
      },
    },
    isBusy,
    error,
    history: ownerMessages(chat),
    activeTurn: findActiveTurn(chat),
    queued,
    queueLine: queueLine(chat),
    sentNow: steerOutcome(chat),
    canSend: isSendable,
    canSendNow: isSendable && sendNowTurnId !== null,
    canStop: isConnected && !isBusy && stopTarget(chat) !== null,
  };
}

export type ChatSession = ReturnType<typeof useChatSession>;
