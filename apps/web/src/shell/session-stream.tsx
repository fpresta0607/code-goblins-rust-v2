import { Fragment, useMemo, useState, type ReactNode } from "react";
import { turnStep } from "../chat-activity";
import { TURN_WINDOW, windowTurns } from "../chat-session";
import type { Show } from "../shows-api";
import type { EmptyView } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { IconButton } from "../ui/icon-button";
import { joinClasses } from "../ui/join-classes";
import { FoldLine } from "../ui/stream/fold-line";
import { Stream } from "../ui/stream/stream";
import type { Chat } from "../workspace-api";
import { ShowView } from "./show-view";
import { placeShows } from "./shows-model";
import { TurnStream, type Speaker } from "./turn-stream";
import { useFollowScroll } from "./use-follow-scroll";

const NO_SHOWS: readonly Show[] = [];

type SessionStreamProps = {
  chat: Chat;
  speaker: Speaker;
  /** What fills the stream before anything has been said. */
  empty: EmptyView;
  /** Set when something follows the turns, so the stream is not empty without any. */
  hasTrailing?: boolean;
  isDense?: boolean;
  isCentered?: boolean;
  pointsToCards?: boolean;
  shows?: readonly Show[];
  onAskAboutShow?: (text: string) => void;
  trailing?: ReactNode;
  onPickChoice?: (option: string) => void;
};

/** The one stream renderer: the CEO's conversation and every goblin's session. */
export function SessionStream({ chat, speaker, empty, hasTrailing = false, isDense = false, isCentered = false, pointsToCards = true, shows = NO_SHOWS, onAskAboutShow, trailing, onPickChoice }: SessionStreamProps) {
  const [windowSize, setWindowSize] = useState(TURN_WINDOW);
  const { visible, earlierCount } = windowTurns(chat.turns, windowSize);
  const placement = useMemo(() => placeShows(chat.turns, shows), [chat.turns, shows]);
  const { scrollerRef, contentRef, isFollowing, onScroll, jumpToLatest } = useFollowScroll();
  const isEmpty = chat.turns.length === 0 && placement.leading.length === 0 && !hasTrailing;
  return (
    <div className="relative h-full min-h-0">
      <div ref={scrollerRef} onScroll={onScroll} className="h-full overflow-auto">
        <div ref={contentRef} className={joinClasses(isEmpty && "flex h-full flex-col", isCentered && "mx-auto w-composer max-w-full")}>
          {isEmpty ? (
            <EmptyState {...empty} />
          ) : (
            <Stream isDense={isDense}>
              {earlierCount > 0 && <FoldLine icon="arrow-up" label={`${earlierCount} earlier turns`} onClick={() => setWindowSize((current) => current + TURN_WINDOW)} />}
              {earlierCount === 0 && placement.leading.map((show) => <ShowView key={show.seq} show={show} onAsk={onAskAboutShow} />)}
              {visible.map((turn) => {
                const after = placement.afterTurn.get(turn.id);
                return (
                  <Fragment key={turn.id}>
                    <TurnStream chatId={chat.id} turn={turn} step={turnStep(chat, turn.id)} speaker={speaker} pointsToCards={pointsToCards} onPickChoice={onPickChoice} />
                    {after?.map((show) => <ShowView key={show.seq} show={show} onAsk={onAskAboutShow} />)}
                  </Fragment>
                );
              })}
              {trailing}
            </Stream>
          )}
        </div>
      </div>
      {!isFollowing && (
        <div className="absolute right-4 bottom-2 rounded-control bg-surface">
          <IconButton isStrong icon="arrow-down" label="Latest" onClick={jumpToLatest} />
        </div>
      )}
    </div>
  );
}
