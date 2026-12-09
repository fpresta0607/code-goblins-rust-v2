import type { MouseEvent } from "react";
import { formatFinished } from "../figure-format";
import { Goblin } from "../goblin";
import { IconButton } from "../icon-button";

type MessageFootProps = {
  persona: string;
  speaker: string;
  finishedAtMs: number;
  onCopy: (at: { x: number; y: number }) => void;
};

export function MessageFoot({ persona, speaker, finishedAtMs, onCopy }: MessageFootProps) {
  const copyFromButton = (event: MouseEvent<HTMLButtonElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    onCopy({ x: box.left + box.width / 2, y: box.top });
  };
  return (
    <div data-feature="message-foot" className="flex items-center gap-2 text-xs text-muted">
      <Goblin persona={persona} state="idle" size="sm" label={speaker} />
      <time dateTime={new Date(finishedAtMs).toISOString()}>{formatFinished(finishedAtMs)}</time>
      <IconButton icon="copy" label="Copy" onClick={copyFromButton} />
    </div>
  );
}
