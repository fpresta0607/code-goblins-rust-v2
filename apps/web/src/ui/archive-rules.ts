import { ARCHIVE_KINDS, type Archived, type ArchivedPage, type ArchivedTurn, type ArchivedUnit, type ArchiveKind } from "../settings-api.ts";
import { formatFinished, formatSize, monthOf } from "./figure-format.ts";

export type ArchiveListing = Readonly<Record<ArchiveKind, ArchivedPage>>;
export type ArchiveRef = { kind: ArchiveKind; id: string };

export const EMPTY_ARCHIVE: ArchiveListing = { chat: { units: [], next: null }, turns: { units: [], next: null } };

const ARCHIVE_TIME_ZONE = "UTC";

export function archiveKey(ref: ArchiveRef): string {
  return `${ref.kind}:${ref.id}`;
}

export function isOpenUnit(unit: ArchivedUnit, open: ArchiveRef | null): boolean {
  return open !== null && open.kind === unit.kind && open.id === unit.id;
}

function newestFirst(left: ArchivedUnit, right: ArchivedUnit): number {
  if (left.settled_at_ms !== right.settled_at_ms) return right.settled_at_ms - left.settled_at_ms;
  if (left.kind !== right.kind) return left.kind < right.kind ? -1 : 1;
  return left.id < right.id ? 1 : left.id > right.id ? -1 : 0;
}

export function kindsWithMore(listing: ArchiveListing): ArchiveKind[] {
  return ARCHIVE_KINDS.filter((kind) => listing[kind].next !== null);
}

export function archiveEntries(listing: ArchiveListing): { entries: ArchivedUnit[]; hasMore: boolean } {
  const unread = kindsWithMore(listing);
  const floor = Math.max(-Infinity, ...unread.map((kind) => listing[kind].units.at(-1)?.settled_at_ms ?? Infinity));
  const entries = ARCHIVE_KINDS.flatMap((kind) => listing[kind].units)
    .filter((unit) => unit.settled_at_ms >= floor)
    .sort(newestFirst);
  return { entries, hasMore: unread.length > 0 };
}

export function withPage(listing: ArchiveListing, kind: ArchiveKind, page: ArchivedPage): ArchiveListing {
  const known = new Set(listing[kind].units.map((unit) => unit.id));
  return { ...listing, [kind]: { units: [...listing[kind].units, ...page.units.filter((unit) => !known.has(unit.id))], next: page.next } };
}

export function archiveName(unit: ArchivedUnit): string {
  if (unit.kind === "turns") return "CEO chat";
  return unit.project_id === "" ? "Chat" : `Chat in ${unit.project_id}`;
}

export function formatArchiveDate(at: number, timeZone?: string): string {
  return new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric", timeZone }).format(at);
}

export function archiveDetail(unit: ArchivedUnit, timeZone?: string): string {
  return `${formatArchiveDate(unit.settled_at_ms, timeZone)}, ${formatSize(unit.bytes)}`;
}

export function archivedTitle(archived: Archived): string | null {
  const { name, spec } = archived.record;
  const title = [name, spec?.title].find((candidate) => typeof candidate === "string" && candidate.trim() !== "");
  return title?.trim() ?? null;
}

export function monthTitle(month: string): string {
  const [year, monthNumber] = month.split("-").map(Number);
  return new Intl.DateTimeFormat("en-US", { month: "long", year: "numeric", timeZone: ARCHIVE_TIME_ZONE }).format(Date.UTC(year, monthNumber - 1, 1));
}

export function canDeleteMonth(month: string, now: number): boolean {
  return month < monthOf(now, ARCHIVE_TIME_ZONE);
}

export type DeleteConfirmText = { title: string; line: string; label: string };

export function deleteConfirmText(month: string): DeleteConfirmText {
  const title = monthTitle(month);
  return {
    title: `Delete the archive through ${title}?`,
    line: `Every chat, CEO turn and quest archived in ${title} or earlier goes for good`,
    label: `Delete archive through ${title}`,
  };
}

const TURN_STATE_WORDS: Readonly<Record<string, string>> = { completed: "done", failed: "failed", cancelled: "stopped" };

export function turnText(turn: ArchivedTurn): string | null {
  const text = turn.text?.trim() ?? "";
  return text === "" ? null : text;
}

export type TurnReply = { messages: string[]; cut: string | null };

export function turnReply(archived: Archived, turn: ArchivedTurn): TurnReply | null {
  const reply = archived.replies.find((candidate) => candidate.turn_id === turn.id);
  if (reply === undefined) return null;
  const messages = reply.messages.map((message) => message.trim()).filter((message) => message !== "");
  const cut = reply.cut ?? null;
  return messages.length === 0 && cut === null ? null : { messages, cut };
}

export function turnLine(turn: ArchivedTurn, timeZone?: string): string {
  const state = TURN_STATE_WORDS[turn.state] ?? turn.state;
  const at = turn.created_at_ms ?? turn.updated_at_ms;
  return at === undefined ? state : `${state}, ${formatFinished(at, "en-US", timeZone)}`;
}
