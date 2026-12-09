import { useEffect, useRef, useState } from "react";

// How close to the end still counts as reading the latest output.
const FOLLOW_SLACK_PX = 24;

type Scroll = { wasFollowing: boolean; previousTop: number; top: number; height: number; clientHeight: number };

export function isFollowingAfterScroll({ wasFollowing, previousTop, top, height, clientHeight }: Scroll): boolean {
  const isAtEnd = height - top - clientHeight <= FOLLOW_SLACK_PX;
  return isAtEnd || (wasFollowing && top >= previousTop);
}

/** Keeps a stream on its newest output until the reader scrolls up. */
export function useFollowScroll() {
  const scrollerRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const isFollowingRef = useRef(true);
  const shownTopRef = useRef(0);
  const [isFollowing, setIsFollowing] = useState(true);

  useEffect(() => {
    const scroller = scrollerRef.current;
    const content = contentRef.current;
    if (!scroller || !content) return;
    const observer = new ResizeObserver(() => {
      if (!isFollowingRef.current) return;
      scroller.scrollTop = scroller.scrollHeight;
      shownTopRef.current = scroller.scrollTop;
    });
    observer.observe(content);
    return () => observer.disconnect();
  }, []);

  const follow = (shouldFollow: boolean) => {
    isFollowingRef.current = shouldFollow;
    setIsFollowing(shouldFollow);
  };

  return {
    scrollerRef,
    contentRef,
    isFollowing,
    onScroll: () => {
      const scroller = scrollerRef.current;
      if (!scroller) return;
      const { scrollTop: top, scrollHeight: height, clientHeight } = scroller;
      follow(isFollowingAfterScroll({ wasFollowing: isFollowingRef.current, previousTop: shownTopRef.current, top, height, clientHeight }));
      shownTopRef.current = top;
    },
    jumpToLatest: () => {
      const scroller = scrollerRef.current;
      if (scroller) {
        scroller.scrollTop = scroller.scrollHeight;
        shownTopRef.current = scroller.scrollTop;
      }
      follow(true);
    },
  };
}
