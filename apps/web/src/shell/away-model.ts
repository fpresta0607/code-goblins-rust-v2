import type { IconName } from "../Icon";
import type { AwayAct, AwayDecision, AwayNeed, AwayReport, AwayStatus, AwayTask, OwnersReason } from "../settings-api.ts";
import { toWords } from "../stream-items.ts";
import type { CardFact } from "../ui/cards/fact-list";
import type { DecisionLine } from "../ui/cards/decision-row";
import type { ReportGoblin, ReportLine } from "../ui/cards/report-row";
import type { ComposerMode } from "../ui/composer-mode.ts";
import type { PreferenceStorage } from "./preferences.ts";

export type AwayPress = "on" | "off";

export type AwayNotice = { text: string; tone: "muted" | "danger" };

export type ReportNames = {
  project: (projectId: string) => string;
  goblinForTask: (taskId: string) => ReportGoblin | null;
  goblinForChat: (chatId: string) => ReportGoblin | null;
};

export type ReportView = {
  duration: string;
  problems: readonly CardFact[];
  needsYou: readonly ReportLine[];
  finished: readonly ReportLine[];
  decisions: readonly DecisionLine[];
  acts: readonly ReportLine[];
  underWay: readonly ReportLine[];
  heldShows: number | null;
};

const CEO_GOBLIN: ReportGoblin = { persona: "ceo", name: "CEO" };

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
const said = (goblin: ReportGoblin | null, ...parts: readonly string[]) => [goblin?.name, ...parts].filter(Boolean).join(", ");

function taskLine(task: AwayTask, icon: IconName, stateWord: string, names: ReportNames): ReportLine {
  const goblin = names.goblinForTask(task.task_id);
  return { id: task.task_id, icon, title: task.title || task.task_id, detail: said(goblin, names.project(task.project_id), stateWord), goblin };
}

function decisionLine({ seq, record, changed_to: changedTo }: AwayDecision, forWhom: string): DecisionLine {
  const chose = record.subject.kind === "proposal" ? (record.decided === "approve" ? "Approved" : "Declined") : `Chose ${record.decided}`;
  return { seq, question: record.question, detail: `${chose}, for ${forWhom}`, options: record.options, evidence: record.evidence, changedTo: changedTo ?? null, goblin: CEO_GOBLIN };
}

function actLine(act: AwayAct, index: number, names: ReportNames): ReportLine {
  const id = `act-${index}`;
  switch (act.kind) {
    case "answered_question":
      return { id, icon: "question", title: "Answered a question", detail: `${names.project(act.project_id)}, in your name`, goblin: null };
    case "resolved_proposal":
      return { id, icon: "list", title: act.decision === "approved" ? "Approved a plan" : "Declined a plan", detail: "in your name", goblin: null };
    case "delivery":
      return { id, icon: act.operation === "merge" ? "merge" : act.operation === "ship" ? "pull-request" : "commit", title: `${toWords(act.operation)} started`, detail: `${names.project(act.project_id)}, in your name`, goblin: null };
  }
}

function needLine(need: AwayNeed, index: number, names: ReportNames): ReportLine {
  const id = `need-${index}`;
  switch (need.kind) {
    case "question":
      return { id, icon: "question", title: firstLine(need.prompt), detail: said(null, names.project(need.project_id), "question"), goblin: null };
    case "proposal":
      return { id, icon: "list", title: need.title, detail: said(CEO_GOBLIN, "plan to review"), goblin: CEO_GOBLIN };
    case "step":
      return { id, icon: "key", title: firstLine(need.what), detail: said(CEO_GOBLIN, REASON_WORDS[need.why]), goblin: CEO_GOBLIN };
    case "landing": {
      const goblin = names.goblinForTask(need.task_id);
      return { id, icon: "merge", title: need.title || need.task_id, detail: said(goblin, names.project(need.project_id), "waiting to land"), goblin };
    }
    case "permission": {
      const goblin = names.goblinForChat(need.chat_id);
      return { id, icon: "shield", title: need.title, detail: said(goblin, "permission to run"), goblin };
    }
    case "connector_approval":
      return { id, icon: "plug", title: toWords(need.tool), detail: said(null, toWords(need.server_id), "call to approve"), goblin: null };
  }
}

export function reportView(report: AwayReport, names: ReportNames): ReportView {
  return {
    duration: formatStretch(report.ending.ended_at_ms - report.stretch.since_ms),
    problems: [
      ...(report.is_reset ? [{ icon: "warning" as const, text: "Saved when Away was reset", tone: "danger" as const }] : []),
      ...report.notes.map((note) => ({ icon: "warning" as const, text: note, tone: "danger" as const })),
    ],
    needsYou: report.needs_owner.map((need, index) => needLine(need, index, names)),
    finished: report.finished.map((task) => taskLine(task, task.state === "cancelled" ? "close" : "check", FINISHED_WORDS[task.state] ?? lowerWords(task.state), names)),
    decisions: [
      ...report.decided_for_owner.map((decision) => decisionLine(decision, "you")),
      ...report.decided_for_goblins.map((decision) => decisionLine(decision, (decision.record.task_id && names.goblinForTask(decision.record.task_id)?.name) || "a goblin")),
    ],
    acts: report.done_through_owner_api.map((act, index) => actLine(act, index, names)),
    underWay: report.under_way.map((task) => taskLine(task, "task", lowerWords(task.state), names)),
    heldShows: report.shows_withheld ?? null,
  };
}

