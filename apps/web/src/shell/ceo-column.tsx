import { useEffect, useMemo, useRef } from "react";
import { Composer, type ComposerMention, type ComposerSlash } from "../ui/composer";
import { emptyPanel } from "../ui/empty-panels";
import { joinClasses } from "../ui/join-classes";
import { stepTextZoom } from "../text-zoom";
import { SENT_NOW_LINES } from "../ui/send-key-kind";
import type { ChatSession } from "../use-chat-session";
import type { Chat } from "../workspace-api";
import { waitingLine } from "./decision-copy";
import { DictationLine } from "./dictation-line";
import { FirstRun } from "./first-run";
import type { HomeBlocker } from "./home-composer";
import { QueuedRow } from "./queued-row";
import { SessionStream } from "./session-stream";
import { useShell } from "./shell-context";
import { areShowsHeld, chatShows } from "./shows-model";
import { StatusLine } from "./status-line";
import { StreamNote } from "./stream-note";
import { Tour } from "./tour";
import { isTourShown } from "./tour-model";
import type { Speaker } from "./turn-stream";
import type { ComposerVoice } from "./use-composer-dictation";
import { useComposerPreferences } from "./use-composer-preferences";
import { usePermissionMode } from "./use-permission-mode";

const CEO_SPEAKER: Speaker = { persona: "ceo", name: "CEO" };

type CeoColumnProps = {
  chat: Chat | undefined;
  session: ChatSession;
  slash: ComposerSlash & { error: string };
  mention: ComposerMention;
  voice: ComposerVoice;
  blocker: HomeBlocker | null;
  connectionError: string;
  focusRevision: number;
};

/** The CEO's one durable conversation beside the tiles. It points to waiting cards and never repeats them. */
export function CeoColumn({ chat, session, slash, mention, voice, blocker, connectionError, focusRevision }: CeoColumnProps) {
  const { away, decisions, isPhone, tiles, tour, moveTour, shows } = useShell();
  const sendKeys = useComposerPreferences();
  const dockRef = useRef<HTMLDivElement>(null);
  const shown = useMemo(() => chatShows(shows, areShowsHeld(away.mode)), [shows, away.mode]);
  const mode = usePermissionMode(chat);
  useEffect(() => {
    if (!isPhone) dockRef.current?.querySelector("textarea")?.focus();
  }, [focusRevision, isPhone]);

  if (!chat || blocker?.isFirstRun) {
    return (
      <section aria-label="CEO" data-feature="ceo" className={joinClasses("h-full min-h-0 min-w-0 overflow-auto p-6", blocker?.isFirstRun && "grid place-content-center justify-items-center")}>
        {blocker?.isFirstRun ? <FirstRun /> : <StatusLine text={blocker?.text ?? "The CEO's conversation is missing"} tone={blocker?.tone ?? "danger"} />}
      </section>
    );
  }

  const isCentered = !isPhone && tiles.tiles.length === 0;
  const failure = session.error || slash.error || mode.error || connectionError;
  const sentNow = session.sentNow && SENT_NOW_LINES[session.sentNow];
  const waiting = waitingLine(decisions.queue);
  return (
    <section aria-label="CEO" data-feature="ceo" className="grid grid-chat h-full min-h-0 min-w-0" onKeyDown={(event) => stepTextZoom(event, localStorage, document.documentElement)}>
      <SessionStream
        chat={chat}
        speaker={CEO_SPEAKER}
        empty={emptyPanel("ceo")}
        hasTrailing={session.queued.length > 0 || waiting !== null || isTourShown(tour)}
        isCentered={isCentered}
        pointsToCards={false}
        shows={shown}
        onAskAboutShow={(text) => {
          session.setDraft(session.draft ? `${session.draft}\n${text}` : text);
          dockRef.current?.querySelector("textarea")?.focus();
        }}
        onPickChoice={(option) => session.setDraft(session.draft ? `${session.draft}\n${option}` : option)}
        trailing={
          <>
            {session.queued.map((message) => (
              <QueuedRow
                key={message.id}
                message={message}
                isBusy={session.isBusy}
                edit={session.editOf(message)}
                onEdit={(text) => session.editQueued(message, text)}
                onSave={() => session.saveEdit(message)}
                onSendNext={() => session.actOnQueued(message, "send_next")}
                onCancel={() => session.actOnQueued(message, "cancel")}
              />
            ))}
            {waiting && <StreamNote icon="inbox" text={waiting.text} note={waiting.note} />}
            <Tour onClose={() => dockRef.current?.querySelector("textarea")?.focus()} />
          </>
        }
      />
      <div ref={dockRef} className={joinClasses(isPhone ? "dock-safe px-3" : "composer-dock", isCentered && "mx-auto w-composer max-w-full")}>
        {away.notice && <StatusLine tone={away.notice.tone} text={away.notice.text} className="pb-2" />}
        {sentNow && <StatusLine tone={sentNow.tone} text={sentNow.text} className="pb-2" />}
        {failure && <StatusLine tone="danger" text={failure} className="pb-2" />}
        <DictationLine voice={voice} className="pb-2" />
        <Composer
          variant="dock"
          mode={away.mode}
          draft={session.draft}
          placeholder="Tell the CEO"
          canSend={session.canSend}
          slash={slash}
          mention={mention}
          history={session.history}
          isCommand={session.isCommand}
          permission={mode.permission}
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
      </div>
    </section>
  );
}
