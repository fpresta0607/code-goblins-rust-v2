import type { PendingUpdate, UpdatesReport } from "../settings-api";
import { formatAgo, joinWords } from "./figure-format.ts";

type UpdateState = PendingUpdate["state"];

const KIND_RANKS: Readonly<Record<PendingUpdate["kind"], number>> = { app: 0, agent: 1, connector: 2, terminal_service: 2, browser: 2 };

const STATE_LABELS: Readonly<Record<UpdateState, string>> = { ready: "ready", applying: "installing", waiting: "waiting", failed: "rolled back", elsewhere: "updated outside Goblins" };

const ACTION_LABELS: Readonly<Record<UpdateState, string | null>> = { ready: "Update", applying: null, waiting: null, failed: "Retry", elsewhere: null };

export function isAppliedElsewhere(update: PendingUpdate): boolean {
  return update.state === "elsewhere" || (update.kind === "agent" && update.part === "program");
}

export function updateKey(update: Pick<PendingUpdate, "kind" | "id" | "part">): string {
  return `${update.kind}-${update.id}-${update.part ?? "whole"}`;
}

/** The app first, then agents, then the rest, each by name. */
export function orderUpdates(updates: readonly PendingUpdate[]): PendingUpdate[] {
  return [...updates].sort((left, right) => KIND_RANKS[left.kind] - KIND_RANKS[right.kind] || left.name.localeCompare(right.name));
}

export function updateStateLabel(state: UpdateState): string {
  return STATE_LABELS[state];
}

/** The one action a pending update offers. None while it installs or waits, or where Goblins does not apply it. */
export function updateActionLabel(update: PendingUpdate): string | null {
  return isAppliedElsewhere(update) ? null : ACTION_LABELS[update.state];
}

/** The one secondary line of an update row: the new version, then what changed or where it stands. */
export function updateDetail(update: PendingUpdate): string {
  if (isAppliedElsewhere(update)) return [`${update.available_version} is out`, update.reason ?? ""].filter(Boolean).join(", ");
  switch (update.state) {
    case "ready":
      return [`${update.available_version} is ready`, update.summary, update.is_restart_required ? "needs a restart" : ""].filter(Boolean).join(", ");
    case "applying":
      return `installing ${update.available_version}`;
    case "waiting":
      if (update.kind === "terminal_service" && update.is_restart_required) return `${update.available_version} installed, reopen Goblins`;
      return update.reason ? `${update.available_version}, ${update.reason}` : `${update.available_version} waits for a quiet moment`;
    case "failed":
      return [`${update.available_version} rolled back`, update.reason ?? ""].filter(Boolean).join(", ");
    case "elsewhere":
      return "";
  }
}

/** The app row's line when the app itself has no update. */
export function appStatus(report: UpdatesReport, now: number): string {
  const unchecked = report.unchecked?.find((part) => part.kind === "app");
  if (unchecked) return unchecked.reason;
  if (report.updates.length > 0) return "up to date";
  return report.checked_at_ms === null ? "not checked yet" : `up to date, checked ${formatAgo(report.checked_at_ms, now)}`;
}

export function readyUpdates(updates: readonly PendingUpdate[]): PendingUpdate[] {
  return orderUpdates(updates).filter((update) => update.state === "ready" && !isAppliedElsewhere(update));
}

export type UpdateNoticeText = { title: string; detail: string; actionLabel: "Update" | "Open" };

/** The one notice for what the checker found: a single update by name, several as a count with their names. */
export function updateNotice(updates: readonly PendingUpdate[]): UpdateNoticeText | null {
  const ready = readyUpdates(updates);
  if (ready.length === 0) return null;
  if (ready.length === 1) {
    const [update] = ready;
    return { title: `${update.name} ${update.available_version}`, detail: update.summary || `from ${update.installed_version}`, actionLabel: "Update" };
  }
  return { title: `${ready.length} updates ready`, detail: joinWords(ready.map((update) => update.name)), actionLabel: "Open" };
}
