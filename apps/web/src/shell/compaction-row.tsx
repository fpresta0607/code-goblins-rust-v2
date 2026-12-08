import { useState } from "react";
import type { StreamItem } from "../stream-items";
import { ActionRow } from "../ui/stream/action-row";
import { StreamNote } from "./stream-note";

/** The one row for a compaction. It opens to the summary the agent kept, when it reported one. */
export function CompactionRow({ compaction }: { compaction: Extract<StreamItem, { kind: "compaction" }> }) {
  const [isOpen, setIsOpen] = useState(false);
  if (compaction.status === "failed") {
    return <StreamNote icon="warning" tone="danger" text={compaction.error ? `Compaction failed: ${compaction.error}` : "Compaction failed"} />;
  }
  return (
    <ActionRow
      icon="fit"
      verb={compaction.status === "running" ? "Compacting" : "Compacted"}
      target="context"
      isOpen={isOpen}
      onToggle={compaction.summary ? () => setIsOpen((current) => !current) : undefined}
    >
      <p className="max-w-measure text-sm wrap-anywhere whitespace-pre-wrap text-muted">{compaction.summary}</p>
    </ActionRow>
  );
}
