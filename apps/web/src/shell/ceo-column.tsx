import { useEffect, useRef } from "react";
import { Composer, type ComposerSlash } from "../ui/composer";
import { joinClasses } from "../ui/join-classes";
import { Keycap } from "../ui/keycap";
import type { ChatSession } from "../use-chat-session";
import type { Chat } from "../workspace-api";
import { FirstRun } from "./first-run";
import type { HomeBlocker } from "./home-composer";
import { QueuedRow } from "./queued-row";
import { SessionStream } from "./session-stream";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { Tour } from "./tour";

type CeoColumnProps = {
  chat: Chat | undefined;
  session: ChatSession;
  slash: ComposerSlash & { error: string };
  blocker: HomeBlocker | null;
  connectionError: string;
  focusRevision: number;
};

/** The CEO's one durable conversation beside the tiles. It points to waiting cards and never repeats them. */
export function CeoColumn({ chat, session, slash, blocker, connectionError, focusRevision }: CeoColumnProps) {
  const { mode, setMode, decisions, openCommandCenter, isPhone, tiles } = useShell();
  const dockRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!isPhone) dockRef.current?.querySelector("textarea")?.focus();
  }, [focusRevision, isPhone]);

  if (!chat || blocker?.isFirstRun) {
    return (
      <section aria-label="CEO" data-feature="ceo" className={joinClasses("wall-chat h-full min-h-0 min-w-0 overflow-auto p-6", blocker?.isFirstRun && "grid place-content-center justify-items-center")}>
        {blocker?.isFirstRun ? <FirstRun /> : <StatusLine text={blocker?.text ?? "The CEO's conversation is missing"} tone={blocker?.tone ?? "danger"} />}
      </section>
    );
  }

  const isCentered = !isPhone && tiles.tiles.length === 0;
  const waitingCount = decisions.queue.length;
  const failure = session.error || slash.error || connectionError;
  return (
    <section aria-label="CEO" data-feature="ceo" className="wall-chat grid grid-chat h-full min-h-0 min-w-0">
      <SessionStream
        chat={chat}
        emptyText="No messages yet"
        isCentered={isCentered}
        pointsToCards={false}
        onPickChoice={(option) => session.setDraft(session.draft ? `${session.draft}\n${option}` : option)}
        trailing={
          <>
            {session.queued.map((message) => (
              <QueuedRow
                key={message.id}
                message={message}
                isBusy={session.isBusy}
                onSendNext={() => session.actOnQueued(message, "send_next")}
                onCancel={() => session.actOnQueued(message, "cancel")}
              />
            ))}
            {waitingCount > 0 && (
              <div>
                <Keycap icon="inbox" count={waitingCount} onClick={openCommandCenter}>
                  Command Center
                </Keycap>
              </div>
            )}
            <Tour onClose={() => dockRef.current?.querySelector("textarea")?.focus()} />
          </>
        }
      />
      <div ref={dockRef} className={joinClasses(isPhone ? "dock-safe px-3" : "px-6 pb-6", isCentered && "mx-auto w-composer max-w-full")}>
        {failure && <StatusLine tone="danger" text={failure} className="pb-2" />}
        <Composer
          variant="dock"
          mode={mode}
          draft={session.draft}
          placeholder="Tell the CEO"
          canSend={session.canSend}
          slash={slash}
          onDraftChange={session.setDraft}
          onModeChange={setMode}
          onSend={session.send}
          onStop={session.canStop ? session.stop : undefined}
        />
      </div>
    </section>
  );
}
