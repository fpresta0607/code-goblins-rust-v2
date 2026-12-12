import type { EntryState, Removal, Train, TrainEntry } from "../merge-train-api.ts";
import type { CheckResult } from "../ui/check-result.ts";
import { formatFinished, formatReset } from "../ui/figure-format.ts";
import type { GoblinState } from "../ui/goblin-art.ts";
import type { LandingCardView, TrainGroupView, TrainReasonView, TrainRowView } from "../ui/train/train-types.ts";
import type { TaskRecord } from "../workspace-api";
import { isQuestInPlay } from "./crew-model.ts";

export type OwnerNeed = "uncertain" | "awaiting_owner" | "failed" | "possible_merge";
export type LandingNeed = { projectId: string; entry: TrainEntry; need: OwnerNeed; readFailure: string | null };
export type ProjectTrain = { projectId: string; train: Train | null; readFailure: string | null };
export type TrainRead = { projectId: string; outcome: { kind: "read"; train: Train } | { kind: "unserved" | "failed"; message: string } };
export type TrainBook = { hasReadTrain: boolean; trains: readonly ProjectTrain[] };

export const NO_TRAIN_BOOK: TrainBook = { hasReadTrain: false, trains: [] };
type QuestStates = readonly Pick<TaskRecord, "id" | "state" | "cleanup">[];

export const PLAIN_REMOVAL = "the owner removed it from the merge train";

export const STATE_WORDS: Readonly<Record<EntryState, string>> = {
  queued: "Queued",
  committing: "Committing",
  updating: "Updating",
  verifying: "Verifying",
  shipping: "Pushing",
  merging: "Merging",
  requested: "In merge queue",
  uncertain: "Uncertain",
  awaiting_owner: "Waiting for you",
  landed: "Landed",
  failed: "Failed",
  removed: "Removed",
};

export const NEED_WORDS: Readonly<Record<OwnerNeed, string>> = {
  uncertain: "Landing to inspect",
  awaiting_owner: "Waits for your approval",
  failed: "Did not land",
  possible_merge: "May have merged",
};

const MAY_HAVE_MERGED = "Removed, may have merged";
const NO_VISIBLE_CHARACTER =
  /^[\s\u00ad\u034f\u061c\u115f\u1160\u17b4\u17b5\u180b-\u180f\u200b-\u200d\u2060-\u2064\u206a-\u206f\u2800\u3164\ufe00-\ufe0f\ufeff\uffa0\u{1d173}-\u{1d17a}\u{e0000}-\u{e007f}\u{e0100}-\u{e01ef}]*$/u;
const REMOVABLE: ReadonlySet<EntryState> = new Set(["queued", "verifying", "requested", "uncertain", "awaiting_owner"]);
const ENDED: ReadonlySet<EntryState> = new Set(["landed", "failed", "removed"]);
const CHECK_RESULTS: Readonly<Record<TrainEntry["checks"], CheckResult>> = { passed: "passed", failed: "failed", pending: "not_run" };
const MARKS: Readonly<Record<EntryState, GoblinState>> = {
  queued: "idle",
  committing: "working",
  updating: "working",
  verifying: "working",
  shipping: "working",
  merging: "working",
  requested: "working",
  uncertain: "waiting",
  awaiting_owner: "waiting",
  landed: "done",
  failed: "failed",
  removed: "idle",
};

export function isPossiblyMerged(entry: Pick<TrainEntry, "state" | "reason" | "has_possible_merge">): boolean {
  return entry.state === "removed" && (entry.has_possible_merge ?? entry.reason !== PLAIN_REMOVAL);
}

export function stateWords(entry: Pick<TrainEntry, "state" | "reason" | "has_possible_merge">): string {
  return isPossiblyMerged(entry) ? MAY_HAVE_MERGED : STATE_WORDS[entry.state];
}

export function canRemove(entry: Pick<TrainEntry, "state">): boolean {
  return REMOVABLE.has(entry.state);
}

export function hasVisibleCharacter(text: string): boolean {
  return !NO_VISIBLE_CHARACTER.test(text);
}

export function shownText(text: string | null): string | null {
  return text !== null && hasVisibleCharacter(text) ? text : null;
}

export function entryTitle(entry: Pick<TrainEntry, "title" | "task_id">): string {
  return hasVisibleCharacter(entry.title) ? entry.title : entry.task_id;
}

function isLatestOfQuest(entry: TrainEntry, entries: readonly TrainEntry[]): boolean {
  return !entries.some((other) => other.task_id === entry.task_id && other.position > entry.position);
}

function isQuestStillOpen(taskId: string, quests: QuestStates): boolean {
  const quest = quests.find((candidate) => candidate.id === taskId);
  return quest === undefined || isQuestInPlay(quest);
}

export function ownerNeed(entry: TrainEntry, entries: readonly TrainEntry[], quests: QuestStates): OwnerNeed | null {
  if (entry.state === "uncertain" || entry.state === "awaiting_owner") return entry.state;
  const need = entry.state === "failed" ? "failed" : isPossiblyMerged(entry) ? "possible_merge" : null;
  if (need === null || !isLatestOfQuest(entry, entries) || !isQuestStillOpen(entry.task_id, quests)) return null;
  return need;
}

function byOwnerOrder(first: LandingNeed, second: LandingNeed): number {
  const isFirstFailed = first.need === "failed";
  const isSecondFailed = second.need === "failed";
  if (isFirstFailed !== isSecondFailed) return isFirstFailed ? 1 : -1;
  if (isFirstFailed && first.entry.position !== second.entry.position) return second.entry.position - first.entry.position;
  return first.projectId.localeCompare(second.projectId) || first.entry.position - second.entry.position;
}

export function nextTrainBook(previous: TrainBook, reads: readonly TrainRead[]): TrainBook {
  const hasReadTrain = previous.hasReadTrain || reads.some((read) => read.outcome.kind === "read");
  if (!hasReadTrain && reads.every((read) => read.outcome.kind === "unserved")) return { hasReadTrain, trains: [] };
  const lastGood = (projectId: string) => previous.trains.find((shown) => shown.projectId === projectId)?.train ?? null;
  return {
    hasReadTrain,
    trains: reads.map(({ projectId, outcome }) =>
      outcome.kind === "read" ? { projectId, train: outcome.train, readFailure: null } : { projectId, train: lastGood(projectId), readFailure: outcome.message },
    ),
  };
}

export function outOfDate(readFailure: string | null): string | null {
  return readFailure === null ? null : `Possibly out of date: ${readFailure}`;
}

export function landingNeeds(trains: readonly ProjectTrain[], quests: QuestStates): LandingNeed[] {
  return trains
    .flatMap(({ projectId, train, readFailure }) => {
      const entries = train?.entries ?? [];
      return entries.flatMap((entry) => {
        const need = ownerNeed(entry, entries, quests);
        return need === null ? [] : [{ projectId, entry, need, readFailure }];
      });
    })
    .sort(byOwnerOrder);
}

export function trainOrder(entries: readonly TrainEntry[]): { open: TrainEntry[]; ended: TrainEntry[] } {
  return {
    open: entries.filter((entry) => !ENDED.has(entry.state)).sort((first, second) => first.position - second.position),
    ended: entries.filter((entry) => ENDED.has(entry.state)).sort((first, second) => second.position - first.position),
  };
}

export function withRemoval(train: Train, removal: Removal): Train {
  return { ...train, entries: train.entries.map((entry) => (entry.id === removal.id ? { ...entry, ...removal } : entry)) };
}

export function reasonView(entry: Pick<TrainEntry, "state" | "reason" | "has_possible_merge">): TrainReasonView | null {
  const text = shownText(entry.reason);
  return text === null ? null : { text, isPossibleMerge: isPossiblyMerged(entry) };
}

export function entryDetail(entry: TrainEntry, nowMs: number, timeZone?: string): string {
  const deadline = entry.deadline_ms === null ? null : `deadline ${formatReset(entry.deadline_ms, nowMs, timeZone)}`;
  return [stateWords(entry), deadline, `position ${entry.position}`].filter((part) => part !== null).join(", ");
}

function rowView(entry: TrainEntry, entries: readonly TrainEntry[], quests: QuestStates, isFresh: boolean, nowMs: number, timeZone?: string): TrainRowView {
  const isWaitingOnOwner = ownerNeed(entry, entries, quests) !== null;
  return {
    id: entry.id,
    quest: { taskId: entry.task_id, title: entryTitle(entry) },
    detail: entryDetail(entry, nowMs, timeZone),
    mark: isWaitingOnOwner ? "waiting" : MARKS[entry.state],
    reason: reasonView(entry),
    note: shownText(entry.note),
    canRemove: isFresh && canRemove(entry),
    checks: CHECK_RESULTS[entry.checks],
    pullRequestUrl: entry.pull_request_url,
  };
}

export function landingCardView(landing: LandingNeed, persona: string, project: string, nowMs: number, timeZone?: string): LandingCardView {
  const { entry } = landing;
  return {
    entryId: entry.id,
    taskId: entry.task_id,
    persona,
    title: entryTitle(entry),
    project,
    need: NEED_WORDS[landing.need],
    detail: entryDetail(entry, nowMs, timeZone),
    reason: reasonView(entry),
    note: shownText(entry.note),
    outOfDate: outOfDate(landing.readFailure),
    canRemove: landing.readFailure === null && canRemove(entry),
  };
}

export function trainGroups(trains: readonly ProjectTrain[], quests: QuestStates, projectName: (projectId: string) => string, nowMs: number, timeZone?: string, shouldShowEmpty = false): TrainGroupView[] {
  return trains.flatMap(({ projectId, train, readFailure }): TrainGroupView[] => {
    const name = projectName(projectId);
    if (train === null) return readFailure === null ? [] : [{ projectId, name, content: { kind: "error", message: readFailure } }];
    const { hold, entries, open_not_listed: moreOpen } = train;
    if (!shouldShowEmpty && hold === null && entries.length === 0 && moreOpen === 0 && readFailure === null) return [];
    const { open, ended } = trainOrder(entries);
    const rows = (listed: readonly TrainEntry[]) => listed.map((entry) => rowView(entry, entries, quests, readFailure === null, nowMs, timeZone));
    const held = hold === null ? null : { since: formatFinished(hold.held_at_ms, "en-US", timeZone), reason: shownText(hold.reason) };
    return [{ projectId, name, content: { kind: "rows", hold: held, open: rows(open), moreOpen, ended: rows(ended), outOfDate: outOfDate(readFailure) } }];
  });
}
