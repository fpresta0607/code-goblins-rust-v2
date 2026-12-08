import { useState } from "react";
import { formatDuration, type StreamItem } from "../stream-items";
import { FoldLine } from "../ui/stream/fold-line";
import { StreamNote } from "./stream-note";

/** A goblin's thinking as one line with how long it took. A click shows what it thought. */
export function ThoughtFold({ thought }: { thought: Extract<StreamItem, { kind: "thought" }> }) {
  const [isOpen, setIsOpen] = useState(false);
  const label = thought.durationMs === undefined ? "Thought" : `Thought ${formatDuration(thought.durationMs)}`;
  return (
    <div className="grid grid-cols-1 gap-1">
      <FoldLine icon="spark" label={label} isOpen={isOpen} onClick={() => setIsOpen((current) => !current)} />
      {isOpen && (
        <div className="ml-6 grid grid-cols-1 gap-1">
          {thought.text && <p className="max-w-measure text-sm wrap-anywhere whitespace-pre-wrap text-muted">{thought.text}</p>}
          {thought.attachments.map((attachment, index) => (
            <StreamNote key={index} icon={attachment.icon} text={attachment.label} detail={attachment.detail || undefined} />
          ))}
        </div>
      )}
    </div>
  );
}
