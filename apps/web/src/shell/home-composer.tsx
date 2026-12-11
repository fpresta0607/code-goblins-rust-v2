import { useEffect, useRef } from "react";
import { Composer, type ComposerMention, type ComposerSlash } from "../ui/composer";
import { SENT_NOW_LINES } from "../ui/send-key-kind";
import type { ChatSession } from "../use-chat-session";
import { DictationLine } from "./dictation-line";
import { FirstRun } from "./first-run";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { Tour } from "./tour";
import { isTourShown } from "./tour-model";
import { useComposerPreferences } from "./use-composer-preferences";
import type { ComposerVoice } from "./use-composer-dictation";

export type HomeBlocker = { text: string; tone: "muted" | "danger"; isFirstRun: boolean };

type HomeComposerProps = {
  session: ChatSession;
  slash: ComposerSlash & { error: string };
  mention: ComposerMention;
  voice: ComposerVoice;
  blocker: HomeBlocker | null;
  connectionError: string;
  focusRevision: number;
};

/** Home's one composer, or the one line that says why the CEO cannot be reached yet. */
export function HomeComposer({ session, slash, mention, voice, blocker, connectionError, focusRevision }: HomeComposerProps) {
  const { away, isPhone, tour, moveTour } = useShell();
  const sendKeys = useComposerPreferences();
  const frameRef = useRef<HTMLDivElement>(null);
  const isReady = blocker === null;
  useEffect(() => {
    if (isReady && !isPhone) frameRef.current?.querySelector("textarea")?.focus();
  }, [focusRevision, isPhone, isReady]);

  if (blocker?.isFirstRun) return <FirstRun />;
  if (blocker) return <StatusLine text={blocker.text} tone={blocker.tone} />;
  const failure = session.error || slash.error || connectionError;
  const sentNow = session.sentNow && SENT_NOW_LINES[session.sentNow];
  return (
    <>
      <div ref={frameRef} data-feature="composer" className="grid w-composer max-w-full grid-cols-1 justify-items-center gap-2">
        <Composer
          variant="hero"
          mode={away.mode}
          draft={session.draft}
          placeholder="Tell the CEO what to build"
          canSend={session.canSend}
          slash={slash}
          mention={mention}
          history={session.history}
          isCommand={session.isCommand}
          onDraftChange={session.setDraft}
          onModeSwitch={away.switchMode}
          attachments={session.attached}
          isWaitingForTurn={session.isWaitingForTurn}
          onSend={session.send}
          onSendNow={session.canSendNow ? session.sendNow : undefined}
          sendKeys={sendKeys}
          onStop={session.canStop ? session.stop : undefined}
          onDismiss={isTourShown(tour) ? () => moveTour("leave") : undefined}
          onDictate={voice.onDictate}
          dictationPhase={voice.phase}
        />
        <DictationLine voice={voice} />
        {away.notice && <StatusLine tone={away.notice.tone} text={away.notice.text} />}
        {sentNow && <StatusLine tone={sentNow.tone} text={sentNow.text} />}
        {failure && <StatusLine tone="danger" text={failure} />}
      </div>
      <Tour onClose={() => frameRef.current?.querySelector("textarea")?.focus()} />
    </>
  );
}
