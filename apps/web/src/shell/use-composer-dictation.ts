import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { appendDictation, type DictationPane, type DictationPhase } from "../dictation";
import type { Dictation } from "./use-dictation";

export type ComposerVoice = { phase: DictationPhase; note: string; onDictate: (() => void) | undefined };

type VoiceTarget = { key: string | undefined; pane: DictationPane; projectId: string | null; field?: RefObject<HTMLElement | null>; draft: string; setDraft: (draft: string) => void };

export function useComposerDictation(dictation: Dictation, { key, pane, projectId, field, draft, setDraft }: VoiceTarget): ComposerVoice {
  const latest = useRef({ draft, setDraft });
  useLayoutEffect(() => {
    latest.current = { draft, setDraft };
  });
  const { register, toggle, state } = dictation;
  useEffect(() => {
    if (!key || !projectId) return;
    return register({ key, pane, projectId, field, insert: (text) => latest.current.setDraft(appendDictation(latest.current.draft, text)) });
  }, [register, key, pane, projectId, field]);

  const isMine = key !== undefined && state.key === key;
  return {
    phase: isMine ? state.phase : "idle",
    note: isMine ? state.note : "",
    onDictate: key && projectId ? () => toggle(key) : undefined,
  };
}
