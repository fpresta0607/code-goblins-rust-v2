import { CHECK_BLOCK_CLASSES, checksLabel, type CheckResult } from "./check-result";
import { joinClasses } from "./join-classes";
import type { Loadable } from "./loadable";

type CheckBlocksProps = {
  checks: Loadable<readonly { result: CheckResult }[]>;
  isCentered?: boolean;
};

export function CheckBlocks({ checks, isCentered = false }: CheckBlocksProps) {
  return (
    <span role="img" aria-label={checksLabel(checks)} className={joinClasses("flex min-h-2 flex-wrap gap-1 py-1", isCentered && "justify-center")}>
      {checks.status === "ready" &&
        checks.data.map((check, index) => (
          <i key={index} className={joinClasses("size-2 flex-none transition-colors motion-reduce:transition-none", CHECK_BLOCK_CLASSES[check.result])} />
        ))}
    </span>
  );
}
