import type { IconName } from "../../Icon";

export const GIT_SECTIONS = ["pull-requests", "merge-train", "issues", "changes"] as const;
export type GitSection = (typeof GIT_SECTIONS)[number];

export const GIT_SECTION_VIEWS: Readonly<Record<GitSection, { label: string; icon: IconName }>> = {
  "pull-requests": { label: "Pull requests", icon: "pull-request" },
  "merge-train": { label: "Merge train", icon: "merge" },
  issues: { label: "Issues", icon: "issue" },
  changes: { label: "Changes", icon: "diff" },
};

export function isGitSection(value: unknown): value is GitSection {
  return typeof value === "string" && (GIT_SECTIONS as readonly string[]).includes(value);
}
