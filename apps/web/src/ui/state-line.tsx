import { Icon } from "../Icon";
import { TextButton } from "./text-button";

type StateLineProps = { kind: "loading"; text?: string } | { kind: "note"; text: string } | { kind: "error"; text: string; onRetry?: () => void };

/** The one line a group shows in place of its rows: loading, empty, not served yet, or failed. */
export function StateLine(props: StateLineProps) {
  if (props.kind === "loading") {
    return (
      <p role="status" className="flex min-h-control-md items-center gap-2 text-muted">
        <span aria-hidden="true" className="flex gap-1">
          <i className="pip" />
          <i className="pip" />
          <i className="pip" />
        </span>
        {props.text ?? "Loading"}
      </p>
    );
  }
  if (props.kind === "note") return <p className="flex min-h-control-md items-center text-muted">{props.text}</p>;
  return (
    <div role="alert" className="flex min-h-control-md items-center gap-2 text-danger">
      <Icon name="warning" className="flex-none" />
      <span className="min-w-0 flex-1 wrap-anywhere">{props.text}</span>
      {props.onRetry && <TextButton onClick={props.onRetry}>Retry</TextButton>}
    </div>
  );
}
