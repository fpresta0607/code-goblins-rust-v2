import { useEffect, useRef } from "react";
import { readToken, toMilliseconds } from "./read-token";
import type { CopiedNotice } from "./use-copy-on-select";

export function CopiedNote({ notice, onGone }: { notice: CopiedNotice; onGone: () => void }) {
  const noteRef = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    const isStill = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const duration = toMilliseconds(readToken("--copied-note-stay"));
    const fadeFrom = 1 - toMilliseconds(readToken("--dur-base")) / duration;
    const stay = noteRef.current?.animate([{ opacity: 1 }, { opacity: 1, offset: fadeFrom }, { opacity: 0 }], {
      duration,
      easing: isStill ? "steps(1, end)" : "linear",
      fill: "forwards",
    });
    stay?.finished.then(onGone, () => {});
    return () => stay?.cancel();
  }, [onGone]);

  return (
    <p
      ref={noteRef}
      role="status"
      data-feature="copied"
      style={{ left: notice.x, top: notice.y }}
      className="copied-note pointer-events-none fixed z-20 rounded-control bg-surface px-2 py-1 text-xs text-muted"
    >
      Copied
    </p>
  );
}
