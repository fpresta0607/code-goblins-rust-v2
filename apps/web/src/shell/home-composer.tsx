import { useEffect, useRef } from "react";
import { Composer, type ComposerSlash } from "../ui/composer";
import type { ChatSession } from "../use-chat-session";
import { FirstRun } from "./first-run";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { Tour } from "./tour";

export type HomeBlocker = { text: string; tone: "muted" | "danger"; isFirstRun: boolean };

type HomeComposerProps = {
  session: ChatSession;
  slash: ComposerSlash & { error: string };
  blocker: HomeBlocker | null;
  connectionError: string;
  focusRevision: number;
};

/** Home's one composer, or the one line that says why the CEO cannot be reached yet. */
export function HomeComposer({ session, slash, blocker, connectionError, focusRevision }: HomeComposerProps) {
  const { mode, setMode, isPhone } = useShell();
  const frameRef = useRef<HTMLDivElement>(null);
  const isReady = blocker === null;
  useEffect(() => {
    if (isReady && !isPhone) frameRef.current?.querySelector("textarea")?.focus();
  }, [focusRevision, isPhone, isReady]);

  if (blocker?.isFirstRun) return <FirstRun />;
  if (blocker) return <StatusLine text={blocker.text} tone={blocker.tone} />;
  const failure = session.error || slash.error || connectionError;
  return (
    <>
      <div ref={frameRef} data-feature="composer" className="grid w-composer max-w-full grid-cols-1 justify-items-center gap-2">
        <Composer
          variant="hero"
          mode={mode}
          draft={session.draft}
          placeholder="Tell the CEO what to build"
          canSend={session.canSend}
          slash={slash}
          onDraftChange={session.setDraft}
          onModeChange={setMode}
          onSend={session.send}
          onStop={session.canStop ? session.stop : undefined}
        />
        {failure && <StatusLine tone="danger" text={failure} />}
      </div>
      <Tour onClose={() => frameRef.current?.querySelector("textarea")?.focus()} />
    </>
  );
}
