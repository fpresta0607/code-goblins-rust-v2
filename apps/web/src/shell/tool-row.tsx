import { useState } from "react";
import { formatDuration, type ToolItem } from "../stream-items";
import { providerName } from "../ui/provider-name";
import { StateMark } from "../ui/state-mark";
import { ActionRow } from "../ui/stream/action-row";
import { ConnectorRow } from "../ui/stream/connector-row";
import { DiffCounts } from "../ui/stream/diff-counts";
import { ToolDetailView } from "./tool-detail";

/** One thing a goblin did. It opens to what the call reported: its output or its edit. A call that reported nothing is not a control. */
export function ToolRow({ tool }: { tool: ToolItem }) {
  const [isOpen, setIsOpen] = useState(false);
  const duration = tool.durationMs === undefined ? undefined : formatDuration(tool.durationMs);
  const { detail } = tool;
  const toggle = detail ? () => setIsOpen((current) => !current) : undefined;
  const opened = detail && <ToolDetailView detail={detail} />;
  if (tool.kind === "connector") {
    return (
      <ConnectorRow provider={tool.server} name={providerName(tool.server)} tool={tool.tool} duration={duration} isFailed={tool.status === "failed"} isOpen={detail ? isOpen : undefined} onOpen={toggle}>
        {opened}
      </ConnectorRow>
    );
  }
  const diffs = detail?.content.flatMap((item) => (item.kind === "diff" ? [item] : [])) ?? [];
  const hasNote = tool.status === "running" || tool.status === "failed" || duration !== undefined || diffs.length > 0;
  return (
    <ActionRow
      icon={tool.icon}
      verb={tool.verb}
      target={tool.target}
      isOpen={isOpen}
      onToggle={toggle}
      note={
        hasNote && (
          <span className="flex items-center gap-2">
            {tool.status === "running" && <StateMark state="working" />}
            {tool.status === "failed" && <span className="text-danger">failed</span>}
            {diffs.length > 0 && <DiffCounts added={diffs.reduce((sum, diff) => sum + diff.added, 0)} removed={diffs.reduce((sum, diff) => sum + diff.removed, 0)} />}
            {duration}
          </span>
        )
      }
    >
      {opened}
    </ActionRow>
  );
}
