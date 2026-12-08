import { useEffect, useRef, useState } from "react";

// How close to the end still counts as reading the latest output.
const FOLLOW_SLACK_PX = 24;

/** Keeps a stream on its newest output until the reader scrolls up. */
export function useFollowScroll() {
  const scrollerRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const isFollowingRef = useRef(true);
  const [isFollowing, setIsFollowing] = useState(true);

  useEffect(() => {
    const scroller = scrollerRef.current;
    const content = contentRef.current;
    if (!scroller || !content) return;
    const observer = new ResizeObserver(() => {
      if (isFollowingRef.current) scroller.scrollTop = scroller.scrollHeight;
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
      if (scroller) follow(scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight <= FOLLOW_SLACK_PX);
    },
    jumpToLatest: () => {
      const scroller = scrollerRef.current;
      if (scroller) scroller.scrollTop = scroller.scrollHeight;
      follow(true);
    },
  };
}
