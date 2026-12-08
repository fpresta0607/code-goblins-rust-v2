import { useState, type ReactNode } from "react";
import { TURN_WINDOW, windowTurns } from "../chat-session";
import { IconButton } from "../ui/icon-button";
import { joinClasses } from "../ui/join-classes";
import { FoldLine } from "../ui/stream/fold-line";
import { Stream } from "../ui/stream/stream";
import type { Chat } from "../workspace-api";
import { StatusLine } from "./status-line";
import { TurnStream } from "./turn-stream";
import { useFollowScroll } from "./use-follow-scroll";

type SessionStreamProps = {
  chat: Chat;
  emptyText: string;
  isDense?: boolean;
  isCentered?: boolean;
  pointsToCards?: boolean;
  trailing?: ReactNode;
  onPickChoice?: (option: string) => void;
};

/** The one stream renderer: the CEO's conversation and every goblin's session. */
export function SessionStream({ chat, emptyText, isDense = false, isCentered = false, pointsToCards = true, trailing, onPickChoice }: SessionStreamProps) {
  const [windowSize, setWindowSize] = useState(TURN_WINDOW);
  const { visible, earlierCount } = windowTurns(chat.turns, windowSize);
  const { scrollerRef, contentRef, isFollowing, onScroll, jumpToLatest } = useFollowScroll();
  return (
    <div className="relative h-full min-h-0">
      <div ref={scrollerRef} onScroll={onScroll} className="h-full overflow-auto">
        <div ref={contentRef} className={joinClasses(isCentered && "mx-auto w-composer max-w-full")}>
          <Stream isDense={isDense}>
            {earlierCount > 0 && <FoldLine icon="arrow-up" label={`${earlierCount} earlier turns`} onClick={() => setWindowSize((current) => current + TURN_WINDOW)} />}
            {chat.turns.length === 0 && <StatusLine text={emptyText} />}
            {visible.map((turn) => (
              <TurnStream key={turn.id} chatId={chat.id} turn={turn} pointsToCards={pointsToCards} onPickChoice={onPickChoice} />
            ))}
            {trailing}
          </Stream>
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
