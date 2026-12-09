import type { IconName } from "../Icon.tsx";
import { MAX_ASK_BYTES, MAX_TITLE_BYTES, type Schedule, type ScheduleEntry, type ScheduleRun, type Timing } from "../schedules-api.ts";
import { formatFinished } from "../ui/figure-format.ts";

export type RepeatChoice = { id: string; name: string };
export type ScheduleFact = { icon: IconName; text: string; tone?: "waiting" | "danger" };
export type ScheduleRow = { id: string; title: string; detail: string; isPaused: boolean; facts: ScheduleFact[] };
export type ScheduleDraft = { projectId: string; title: string; ask: string; when: string; repeatId: string };
export type DraftReading = { kind: "entry"; entry: ScheduleEntry } | { kind: "refused"; problem: string };

export const ONCE = "once";
const HOUR_MS = 3_600_000;
const LOCAL_ENTRY = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})$/;
const WHOLE_SECONDS = /^[1-9]\d*$/;
const UNITS: readonly (readonly [number, string])[] = [
  [604_800, "week"],
  [86_400, "day"],
  [3_600, "hour"],
  [60, "minute"],
  [1, "second"],
];
const PRESET_SECONDS: readonly number[] = [3_600, 86_400, 604_800];
const RESULTS: Readonly<Record<ScheduleRun["state"], Omit<ScheduleFact, "text"> & { words: string }>> = {
  waiting: { icon: "inbox", words: "Waiting for the CEO" },
  in_progress: { icon: "play", words: "With the CEO now" },
  handed: { icon: "check", words: "Handed to the CEO" },
  failed: { icon: "warning", words: "Hand-over failed", tone: "danger" },
  cancelled: { icon: "close", words: "Cancelled before the CEO took it" },
  uncertain: { icon: "question", words: "Uncertain and not repeated", tone: "waiting" },
  withdrawn: { icon: "minus", words: "Withdrawn before it reached the CEO" },
};
const byteLength = (text: string) => new TextEncoder().encode(text).length;
const twoDigits = (value: number) => String(value).padStart(2, "0");
const firstTimeOf = (timing: Timing) => (timing.kind === "once" ? timing.at_ms : timing.first_at_ms);
const repeatIdOf = (timing: Timing) => (timing.kind === "once" ? ONCE : String(timing.interval_seconds));

function everyWords(seconds: number): string {
  const [size, unit] = UNITS.find(([unitSeconds]) => seconds % unitSeconds === 0) ?? UNITS[UNITS.length - 1];
  const count = seconds / size;
  return count === 1 ? `every ${unit}` : `every ${count} ${unit}s`;
}

const capitalized = (words: string) => words.charAt(0).toUpperCase() + words.slice(1);

const ID_WORDS_LIMIT = 40;
const SAVE_MARK_LENGTH = 8;

export function scheduleIdFor(title: string, saveId: string): string {
  const words = title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, ID_WORDS_LIMIT)
    .replace(/^-+|-+$/g, "");
  return `${words || "schedule"}-${saveId.replace(/[^0-9a-z]/gi, "").slice(0, SAVE_MARK_LENGTH).toLowerCase()}`;
}

export function repeatChoices(timing: Timing | null): RepeatChoice[] {
  const saved = timing?.kind === "every" && !PRESET_SECONDS.includes(timing.interval_seconds) ? [timing.interval_seconds] : [];
  return [{ id: ONCE, name: "Once" }, ...[...PRESET_SECONDS, ...saved].map((seconds) => ({ id: String(seconds), name: capitalized(everyWords(seconds)) }))];
}

export function localEntry(atMs: number): string {
  const at = new Date(atMs);
  return `${at.getFullYear()}-${twoDigits(at.getMonth() + 1)}-${twoDigits(at.getDate())}T${twoDigits(at.getHours())}:${twoDigits(at.getMinutes())}`;
}

export function readLocalEntry(text: string): number | null {
  const parts = LOCAL_ENTRY.exec(text);
  if (!parts) return null;
  const [year, month, day, hour, minute] = parts.slice(1).map(Number);
  const at = new Date(year, month - 1, day, hour, minute);
  const isSameMoment = at.getFullYear() === year && at.getMonth() === month - 1 && at.getDate() === day && at.getHours() === hour && at.getMinutes() === minute;
  return isSameMoment ? at.getTime() : null;
}

function nextFullHour(now: number): number {
  const at = new Date(now);
  at.setMinutes(0, 0, 0);
  return at.getTime() + HOUR_MS;
}

export function draftOf(schedule: Schedule | null, projectIds: readonly string[], now: number): ScheduleDraft {
  if (schedule === null) return { projectId: projectIds[0] ?? "", title: "", ask: "", when: localEntry(nextFullHour(now)), repeatId: ONCE };
  return { projectId: schedule.project_id, title: schedule.title, ask: schedule.ask, when: localEntry(firstTimeOf(schedule.timing)), repeatId: repeatIdOf(schedule.timing) };
}

export function readDraft(draft: ScheduleDraft, saved: Schedule | null, now: number): DraftReading {
  const refused = (problem: string): DraftReading => ({ kind: "refused", problem });
  const title = draft.title.trim();
  const ask = draft.ask.trim();
  if (draft.projectId === "") return refused("Pick a project");
  if (title === "") return refused("Enter a title");
  if (byteLength(title) > MAX_TITLE_BYTES) return refused("That title is too long");
  if (ask === "") return refused("Enter the ask");
  if (byteLength(ask) > MAX_ASK_BYTES) return refused("That ask is too long");
  if (draft.repeatId !== ONCE && !WHOLE_SECONDS.test(draft.repeatId)) return refused("Pick how it repeats");
  const isTimeKept = saved !== null && draft.when === localEntry(firstTimeOf(saved.timing));
  const entered = isTimeKept ? firstTimeOf(saved.timing) : readLocalEntry(draft.when);
  if (entered === null) return refused("Pick a time");
  const isTimingKept = isTimeKept && draft.repeatId === repeatIdOf(saved.timing);
  if (!isTimingKept && entered <= now) return refused("Pick a time ahead");
  const timing: Timing = draft.repeatId === ONCE ? { kind: "once", at_ms: entered } : { kind: "every", first_at_ms: entered, interval_seconds: Number(draft.repeatId) };
  return { kind: "entry", entry: { project_id: draft.projectId, title, ask, timing } };
}

function missedFact(run: ScheduleRun, timeZone?: string): ScheduleFact[] {
  if (run.missed_count === 0) return [];
  const listed = [...run.missed_due_at_ms].sort((a, b) => a - b);
  const time = (at: number) => formatFinished(at, "en-US", timeZone);
  const counted = `One run for ${run.missed_count.toLocaleString("en-US")} missed due ${run.missed_count === 1 ? "time" : "times"}`;
  const last = listed[listed.length - 1];
  if (last === undefined) return [{ icon: "warning", text: counted, tone: "waiting" }];
  const isWholeSpanListed = listed.length === run.missed_count;
  const which = !isWholeSpanListed ? `the last ${time(last)}` : listed.length === 1 ? time(last) : `${time(listed[0])} to ${time(last)}`;
  return [{ icon: "warning", text: `${counted}, ${which}`, tone: "waiting" }];
}

function factsOf(schedule: Schedule, timeZone?: string): ScheduleFact[] {
  const time = (at: number) => formatFinished(at, "en-US", timeZone);
  const due: ScheduleFact = schedule.is_paused
    ? { icon: "pause", text: "Paused" }
    : { icon: "clock", text: schedule.next_due_at_ms === null ? "Not due again" : `Next due ${time(schedule.next_due_at_ms)}` };
  const run = schedule.last_run;
  if (run === null) return [due, { icon: "minus", text: "Never run" }];
  const { words, ...mark } = RESULTS[run.state];
  return [due, { ...mark, text: `${words}, due ${time(run.due_at_ms)}` }, ...missedFact(run, timeZone)];
}

export function scheduleRows(schedules: readonly Schedule[], projectName: (projectId: string) => string, timeZone?: string): ScheduleRow[] {
  return schedules.map((schedule) => ({
    id: schedule.id,
    title: schedule.title,
    detail: `${projectName(schedule.project_id)}, ${schedule.timing.kind === "once" ? ONCE : everyWords(schedule.timing.interval_seconds)}`,
    isPaused: schedule.is_paused,
    facts: factsOf(schedule, timeZone),
  }));
}
