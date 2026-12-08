import type { Loadable } from "./loadable.ts";

export type CheckResult = "passed" | "failed" | "not_run";

export const CHECK_BLOCK_CLASSES: Readonly<Record<CheckResult, string>> = {
  passed: "bg-action",
  failed: "bg-danger",
  not_run: "ring-1 ring-muted ring-inset",
};

export const RESULT_WORDS: Readonly<Record<CheckResult, string>> = { passed: "passed", failed: "failed", not_run: "not run" };

const RESULT_ORDER: readonly CheckResult[] = ["passed", "failed", "not_run"];

export function resultsTally(checks: readonly { result: CheckResult }[]): string {
  if (checks.length === 0) return "No checks";
  return RESULT_ORDER.flatMap((result) => {
    const matching = checks.filter((check) => check.result === result).length;
    return matching > 0 ? [`${matching} ${RESULT_WORDS[result]}`] : [];
  }).join(", ");
}

export function checksLabel(checks: Loadable<readonly { result: CheckResult }[]>): string {
  switch (checks.status) {
    case "loading":
      return "Checks loading";
    case "unavailable":
      return "Checks not reported";
    case "error":
      return "Checks not read";
    case "ready": {
      const count = checks.data.length;
      return count === 0 ? "No checks" : `${count} ${count === 1 ? "check" : "checks"}: ${resultsTally(checks.data)}`;
    }
  }
}
