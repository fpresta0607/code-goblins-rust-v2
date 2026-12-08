import { useEffect, useRef } from "react";
import { Composer } from "../ui/composer";
import { TextButton } from "../ui/text-button";
import type { ChatSession } from "../use-chat-session";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

export type HomeBlocker = { text: string; tone: "muted" | "danger"; hasSetup: boolean };

type HomeComposerProps = {
  session: ChatSession;
  blocker: HomeBlocker | null;
  connectionError: string;
  focusRevision: number;
};

/** Home's one composer, or the one line that says why the CEO cannot be reached yet. */
export function HomeComposer({ session, blocker, connectionError, focusRevision }: HomeComposerProps) {
  const { mode, setMode, isPhone } = useShell();
  const frameRef = useRef<HTMLDivElement>(null);
  const isReady = blocker === null;
  useEffect(() => {
    if (isReady && !isPhone) frameRef.current?.querySelector("textarea")?.focus();
  }, [focusRevision, isPhone, isReady]);

  if (blocker) {
    return (
      <div className="grid justify-items-center gap-2">
        <StatusLine text={blocker.text} tone={blocker.tone} />
        {blocker.hasSetup && (
          <TextButton
            onClick={() => {
              window.location.hash = "#legacy";
            }}
          >
            Set up
          </TextButton>
        )}
      </div>
    );
  }
  const failure = session.error || connectionError;
  return (
    <div ref={frameRef} className="grid w-composer max-w-full grid-cols-1 justify-items-center gap-2">
      <Composer
        variant="hero"
        mode={mode}
        draft={session.draft}
        placeholder="Tell the CEO what to build"
        canSend={session.canSend}
        onDraftChange={session.setDraft}
        onModeChange={setMode}
        onSend={session.send}
        onStop={session.canStop ? session.stop : undefined}
      />
      {failure && <StatusLine tone="danger" text={failure} />}
    </div>
  );
}
