/** Unsent text per conversation. It outlives the view that shows it, so a
 * draft survives closing a tile or moving between Home and the chat. */
export function createDraftStore() {
  const drafts = new Map<string, string>();
  const listeners = new Set<() => void>();
  return {
    read(chatId: string): string {
      return drafts.get(chatId) ?? "";
    },
    write(chatId: string, text: string): void {
      if (text) drafts.set(chatId, text);
      else drafts.delete(chatId);
      for (const listener of listeners) listener();
    },
    subscribe(listener: () => void): () => void {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

export type DraftStore = ReturnType<typeof createDraftStore>;
