import { CHECK_BLOCK_CLASSES, checksLabel, type CheckResult } from "./check-result";
import { joinClasses } from "./join-classes";
import type { Loadable } from "./loadable";

export function CheckBlocks({ checks }: { checks: Loadable<readonly { result: CheckResult }[]> }) {
  return (
    <span role="img" aria-label={checksLabel(checks)} className="flex min-h-2 flex-wrap gap-1 py-1">
      {checks.status === "ready" && checks.data.map((check, index) => <i key={index} className={joinClasses("size-2 flex-none", CHECK_BLOCK_CLASSES[check.result])} />)}
    </span>
  );
}
