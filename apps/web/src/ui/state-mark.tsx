import { Icon } from "../Icon";
import { stateMarkKind, type GoblinState } from "./goblin-art";

export function StateMark({ state }: { state: GoblinState }) {
  switch (stateMarkKind(state)) {
    case "pips":
      return (
        <span role="img" aria-label={state} className="flex gap-1">
          <i className="pip" />
          <i className="pip" />
          <i className="pip" />
        </span>
      );
    case "alert":
      return (
        <span role="img" aria-label="waiting" className="text-waiting">
          <Icon name="alert" />
        </span>
      );
    case "check":
      return (
        <span role="img" aria-label="done" className="text-muted">
          <Icon name="check" />
        </span>
      );
    case "failed":
      return (
        <span role="img" aria-label="failed" className="text-danger">
          <Icon name="warning" />
        </span>
      );
    default:
      return null;
  }
}
