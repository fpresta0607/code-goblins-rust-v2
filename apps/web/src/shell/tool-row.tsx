import { formatDuration, type ToolItem } from "../stream-items";
import { providerName } from "../ui/provider-name";
import { StateMark } from "../ui/state-mark";
import { ActionRow } from "../ui/stream/action-row";
import { ConnectorRow } from "../ui/stream/connector-row";

/** One thing a goblin did. The journal carries no command output or edit, so the row has nothing to open. */
export function ToolRow({ tool }: { tool: ToolItem }) {
  const duration = tool.durationMs === undefined ? undefined : formatDuration(tool.durationMs);
  if (tool.kind === "connector") {
    return <ConnectorRow provider={tool.server} name={providerName(tool.server)} tool={tool.tool} duration={duration} isFailed={tool.status === "failed"} />;
  }
  const hasNote = tool.status !== "done" || duration !== undefined;
  return (
    <ActionRow
      icon={tool.icon}
      verb={tool.verb}
      target={tool.target}
      note={
        hasNote && (
          <span className="flex items-center gap-2">
            {tool.status === "running" && <StateMark state="working" />}
            {tool.status === "failed" && <span className="text-danger">failed</span>}
            {duration}
          </span>
        )
      }
    />
  );
}
