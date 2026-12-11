import { Icon, type IconName } from "../../Icon";
import { joinClasses } from "../join-classes";
import type { HostedState } from "./git-types";

const PULL_REQUEST_ICONS: Readonly<Record<HostedState, IconName>> = { open: "pull-request", draft: "pull-request", merged: "merge", closed: "pull-request-closed" };
const ISSUE_ICONS: Readonly<Record<HostedState, IconName>> = { open: "issue", draft: "issue", merged: "issue-closed", closed: "issue-closed" };
const TONES: Readonly<Record<HostedState, string>> = { open: "text-working", draft: "text-muted", merged: "text-compacting", closed: "text-danger" };
export const STATE_NAMES: Readonly<Record<HostedState, string>> = { open: "Open", draft: "Draft", merged: "Merged", closed: "Closed" };

export function HostedStateIcon({ state, isIssue = false }: { state: HostedState; isIssue?: boolean }) {
  return (
    <span role="img" aria-label={STATE_NAMES[state]} title={STATE_NAMES[state]} className={joinClasses("grid h-6 place-items-center", TONES[state])}>
      <Icon name={(isIssue ? ISSUE_ICONS : PULL_REQUEST_ICONS)[state]} />
    </span>
  );
}
