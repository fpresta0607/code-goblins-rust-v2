import { Icon, type IconName } from "../../Icon";
import type { ConnectionState } from "./connection-types";

const ICON_MARKS: Readonly<Partial<Record<ConnectionState, { icon: IconName; className: string }>>> = {
  on: { icon: "check", className: "text-working" },
  ran: { icon: "check", className: "text-muted" },
  waiting: { icon: "alert", className: "text-waiting" },
  unknown: { icon: "warning", className: "text-danger" },
};

export function ConnectionMark({ state }: { state: ConnectionState }) {
  if (state === "running") {
    return (
      <span role="img" aria-label="running" className="flex gap-1">
        <i className="pip" />
        <i className="pip" />
        <i className="pip" />
      </span>
    );
  }
  const mark = ICON_MARKS[state];
  if (!mark) return <span className="text-xs text-muted">{state}</span>;
  return (
    <span role="img" aria-label={state} className={mark.className}>
      <Icon name={mark.icon} />
    </span>
  );
}
