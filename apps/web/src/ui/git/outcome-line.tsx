import { Icon } from "../../Icon";
import { joinClasses } from "../join-classes";
import type { OutcomeView } from "./git-types";

export function OutcomeLine({ outcome }: { outcome: OutcomeView }) {
  return (
    <p role={outcome.tone === "danger" ? "alert" : "status"} className={joinClasses("flex min-h-control-md flex-wrap items-center gap-2", outcome.tone === "danger" ? "text-danger" : "text-muted")}>
      <span className="wrap-anywhere">{outcome.text}</span>
      {outcome.url && (
        <a href={outcome.url} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 rounded-control font-semibold text-text">
          <Icon name="external" />
          Open
        </a>
      )}
    </p>
  );
}
