import { useLayoutEffect, useRef, useState } from "react";
import { joinClasses } from "./join-classes";
import { moreLinesLabel } from "./more-lines";
import { FoldLine } from "./stream/fold-line";

const SHOWN_LINES = 3;

export function ClippedText({ text }: { text: string }) {
  const [isOpen, setIsOpen] = useState(false);
  const [hiddenLines, setHiddenLines] = useState(0);
  const textRef = useRef<HTMLParagraphElement>(null);

  useLayoutEffect(() => {
    const node = textRef.current;
    if (!node || isOpen) return;
    const measure = () => setHiddenLines(node.scrollHeight > node.clientHeight ? Math.ceil(((node.scrollHeight - node.clientHeight) * SHOWN_LINES) / node.clientHeight) : 0);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [isOpen, text]);

  return (
    <div className="grid gap-1">
      <p ref={textRef} className={joinClasses("text-md wrap-anywhere", !isOpen && "line-clamp-3")}>
        <bdi>{text}</bdi>
      </p>
      {!isOpen && hiddenLines > 0 && <FoldLine label={moreLinesLabel(hiddenLines)} isOpen={false} onClick={() => setIsOpen(true)} />}
    </div>
  );
}
