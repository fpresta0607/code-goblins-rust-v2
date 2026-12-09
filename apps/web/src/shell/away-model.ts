import type { IconName } from "../Icon";
import type { AwayAct, AwayDecision, AwayNeed, AwayReport, AwayStatus, AwayTask, OwnersReason } from "../settings-api.ts";
import { toWords } from "../stream-items.ts";
import type { CardFact } from "../ui/cards/fact-list";
import type { DecisionLine } from "../ui/cards/decision-row";
import type { ReportLine } from "../ui/cards/report-row";
import type { ComposerMode } from "../ui/composer-mode.ts";
import type { Stat } from "../ui/stream/stat-group";
import type { PreferenceStorage } from "./preferences.ts";

export type AwayPress = "on" | "off";

export type AwayNotice = { text: string; tone: "muted" | "danger" };

export type ReportNames = { project: (projectId: string) => string; quest: (taskId: string) => string | null };

export type ReportView = {
  duration: string;
  stats: readonly Stat[];
  facts: readonly CardFact[];
  problems: readonly CardFact[];
  finished: readonly ReportLine[];
  decisions: readonly DecisionLine[];
  acts: readonly ReportLine[];
  needsYou: readonly ReportLine[];
  underWay: readonly ReportLine[];
};

export const SEEN_REPORT_KEY = "goblins-away-report-seen";

const MINUTE_MS = 60_000;
const HOUR_MINUTES = 60;
const DAY_HOURS = 24;

const MODE_OF_STATE: Readonly<Record<AwayStatus["switch"]["state"], ComposerMode>> = { off: "ask", on: "away", turning_off: "saving", unreadable: "unreadable" };
const PRESS_OF_MODE: Readonly<Partial<Record<ComposerMode, AwayPress>>> = { ask: "on", away: "off", unreadable: "off" };

const REASON_WORDS: Readonly<Record<OwnersReason, string>> = {
  credentials: "needs your credentials",
  sign_in: "needs your sign-in",
  spend_refused: "your account refused the spend",
  updating_goblins: "updating Goblins is yours",
  tool_refused: "a tool refused it",
  deletes_data_without_verified_backup: "deletes data with no tested backup",
};

const NOTICES: Readonly<Partial<Record<ComposerMode, AwayNotice>>> = {
  saving: { text: "Away is saving its report", tone: "muted" },
  unreadable: { text: "Away cannot be read, so nothing is decided or landed until you reset it", tone: "danger" },
};

const FINISHED_WORDS: Readonly<Record<string, string>> = { ready: "done", cancelled: "cancelled" };

export function awayMode(status: AwayStatus | null, readError: string): ComposerMode {
  if (status) return MODE_OF_STATE[status.switch.state];
  return readError ? "unknown" : "checking";
}

export function switchPress(mode: ComposerMode): AwayPress | null {
  return PRESS_OF_MODE[mode] ?? null;
}

export function awayNotice(mode: ComposerMode): AwayNotice | null {
  return NOTICES[mode] ?? null;
}

export function isSilencing(mode: ComposerMode): boolean {
  return mode === "away" || mode === "unreadable";
}

export function shownReportId(status: AwayStatus | null, seenId: string | null): string | null {
  if (status?.switch.state !== "off" || status.last_report === seenId) return null;
  return status.last_report;
}

export function readSeenReport(storage: Pick<PreferenceStorage, "getItem">): string | null {
  return storage.getItem(SEEN_REPORT_KEY);
}

export function persistSeenReport(stretchId: string, storage: Pick<PreferenceStorage, "setItem">): void {
  storage.setItem(SEEN_REPORT_KEY, stretchId);
}

export function formatStretch(ms: number): string {
  const minutes = Math.floor(ms / MINUTE_MS);
  if (minutes < 1) return "under 1m";
  const hours = Math.floor(minutes / HOUR_MINUTES);
  const days = Math.floor(hours / DAY_HOURS);
  const [whole, part] = days > 0 ? [`${days}d`, hours % DAY_HOURS ? `${hours % DAY_HOURS}h` : ""] : hours > 0 ? [`${hours}h`, minutes % HOUR_MINUTES ? `${minutes % HOUR_MINUTES}m` : ""] : [`${minutes}m`, ""];
  return part ? `${whole} ${part}` : whole;
}

const firstLine = (text: string) => text.split("\n").map((line) => line.trim()).find(Boolean) ?? text;
const lowerWords = (identifier: string) => toWords(identifier).toLowerCase();

function taskLine(task: AwayTask, names: ReportNames, stateWord: string): Omit<ReportLine, "icon"> {
  return { id: task.task_id, title: task.title || task.task_id, detail: `${names.project(task.project_id)}, ${stateWord}` };
}

function decisionLine({ seq, record, changed_to: changedTo }: AwayDecision, forWhom: string): DecisionLine {
  const chose = record.subject.kind === "proposal" ? (record.decided === "approve" ? "Approved" : "Declined") : `Chose ${record.decided}`;
  return { seq, question: record.question, detail: `${chose}, for ${forWhom}`, options: record.options, evidence: record.evidence, changedTo: changedTo ?? null };
}

function actLine(act: AwayAct, index: number, names: ReportNames): ReportLine {
  const id = `act-${index}`;
  switch (act.kind) {
    case "answered_question":
      return { id, icon: "question", title: "Answered a question", detail: `${names.project(act.project_id)}, in your name` };
    case "resolved_proposal":
      return { id, icon: "list", title: act.decision === "approved" ? "Approved a plan" : "Declined a plan", detail: "in your name" };
    case "delivery":
      return { id, icon: act.operation === "merge" ? "merge" : act.operation === "ship" ? "pull-request" : "commit", title: `${toWords(act.operation)} started`, detail: `${names.project(act.project_id)}, in your name` };
  }
}

type NeedWords = { icon: IconName; title: string; why: string; where: string | null };

function needWords(need: AwayNeed, names: ReportNames): NeedWords {
  switch (need.kind) {
    case "question":
      return { icon: "question", title: firstLine(need.prompt), why: "question", where: names.project(need.project_id) };
    case "proposal":
      return { icon: "list", title: need.title, why: "plan to review", where: null };
    case "step":
      return { icon: "key", title: firstLine(need.what), why: REASON_WORDS[need.why], where: null };
    case "landing":
      return { icon: "merge", title: need.title || need.task_id, why: "waiting to land", where: names.project(need.project_id) };
    case "permission":
      return { icon: "shield", title: need.title, why: "permission to run", where: null };
    case "connector_approval":
      return { icon: "plug", title: toWords(need.tool), why: "call to approve", where: toWords(need.server_id) };
  }
}

export function reportView(report: AwayReport, names: ReportNames): ReportView {
  const decisions = [
    ...report.decided_for_owner.map((decision) => decisionLine(decision, "you")),
    ...report.decided_for_goblins.map((decision) => decisionLine(decision, (decision.record.task_id && names.quest(decision.record.task_id)) || "a goblin")),
  ];
  const acts = report.done_through_owner_api.map((act, index) => actLine(act, index, names));
  const needs = report.needs_owner.map((need) => needWords(need, names));
  const needsYou = needs.map(({ icon, title, why, where }, index): ReportLine => ({ id: `need-${index}`, icon, title, detail: where === null ? why : `${where}, ${why}` }));
  const waiting = needs.length;
  const problems: CardFact[] = [
    ...(report.is_reset ? [{ icon: "warning" as const, text: "Saved when Away was reset", tone: "danger" as const }] : []),
    ...report.notes.map((note) => ({ icon: "warning" as const, text: note, tone: "danger" as const })),
  ];
  return {
    duration: formatStretch(report.ending.ended_at_ms - report.stretch.since_ms),
    stats: [
      { value: String(report.finished.length), label: "finished" },
      { value: String(decisions.length + acts.length), label: "decided" },
      { value: String(waiting), label: waiting === 1 ? "needs you" : "need you", ...(waiting > 0 ? { tone: "waiting" as const } : {}) },
      { value: String(report.under_way.length), label: "under way" },
    ],
    facts: [...(waiting > 0 ? needs.map(({ title, why }) => ({ icon: "alert" as const, text: `${title}, ${why}`, tone: "waiting" as const })) : [{ icon: "check" as const, text: "Nothing needs you" }]), ...problems],
    problems,
    finished: report.finished.map((task) => ({ ...taskLine(task, names, FINISHED_WORDS[task.state] ?? lowerWords(task.state)), icon: task.state === "cancelled" ? "close" : "check" })),
    decisions,
    acts,
    needsYou,
    underWay: report.under_way.map((task) => ({ ...taskLine(task, names, lowerWords(task.state)), icon: "task" })),
  };
}
