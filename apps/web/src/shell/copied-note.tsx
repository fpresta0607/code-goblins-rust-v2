import { useEffect, useRef } from "react";
import { readToken } from "./read-token";
import type { CopiedNotice } from "./use-copy-on-select";

const FADE_FROM = 0.85;

export function CopiedNote({ notice, onGone }: { notice: CopiedNotice; onGone: () => void }) {
  const noteRef = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    const isStill = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const stay = noteRef.current?.animate([{ opacity: 1 }, { opacity: 1, offset: FADE_FROM }, { opacity: 0 }], {
      duration: parseFloat(readToken("--copied-note-stay")),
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
