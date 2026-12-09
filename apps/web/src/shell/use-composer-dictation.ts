import { useEffect, useLayoutEffect, useRef } from "react";
import { appendDictation, type DictationPhase } from "../dictation";
import type { Dictation } from "./use-dictation";

export type ComposerVoice = { phase: DictationPhase; note: string; onDictate: (() => void) | undefined };

type VoiceTarget = { chatId: string | undefined; tileId: string | null; projectId: string | null; draft: string; setDraft: (draft: string) => void };

export function useComposerDictation(dictation: Dictation, { chatId, tileId, projectId, draft, setDraft }: VoiceTarget): ComposerVoice {
  const latest = useRef({ draft, setDraft });
  useLayoutEffect(() => {
    latest.current = { draft, setDraft };
  });
  const { register, toggle, state } = dictation;
  useEffect(() => {
    if (!chatId || !projectId) return;
    return register({ chatId, tileId, projectId, insert: (text) => latest.current.setDraft(appendDictation(latest.current.draft, text)) });
  }, [register, chatId, tileId, projectId]);

  const isMine = chatId !== undefined && state.chatId === chatId;
  return {
    phase: isMine ? state.phase : "idle",
    note: isMine ? state.note : "",
    onDictate: chatId && projectId ? () => toggle(chatId) : undefined,
  };
}
