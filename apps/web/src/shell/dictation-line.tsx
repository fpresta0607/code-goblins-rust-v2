import type { DictationPhase } from "../dictation";
import { StatusLine } from "./status-line";
import type { ComposerVoice } from "./use-composer-dictation";

const PHASE_WORDS: Readonly<Record<Exclude<DictationPhase, "idle">, string>> = { starting: "Opening microphone", listening: "Listening", transcribing: "Transcribing" };

export function DictationLine({ voice, className }: { voice: ComposerVoice; className?: string }) {
  if (!voice.note && voice.phase === "idle") return null;
  return (
    <div data-feature="dictation" className={className}>
      {voice.note ? <StatusLine tone="danger" text={voice.note} /> : voice.phase !== "idle" && <StatusLine text={PHASE_WORDS[voice.phase]} />}
    </div>
  );
}
