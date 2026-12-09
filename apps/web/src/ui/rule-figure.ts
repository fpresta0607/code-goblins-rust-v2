import type { ProjectRule } from "../settings-api.ts";

export type RuleTone = "slipped" | "better" | "same";

const COUNT_FORMAT = new Intl.NumberFormat("en-US");

export function ruleFigure({ count, previous_count }: Pick<ProjectRule, "count" | "previous_count">): { text: string; tone: RuleTone } {
  if (previous_count === null || count === previous_count) return { text: count === 0 ? "none" : COUNT_FORMAT.format(count), tone: "same" };
  return { text: `${COUNT_FORMAT.format(count)}, was ${COUNT_FORMAT.format(previous_count)}`, tone: count > previous_count ? "slipped" : "better" };
}
