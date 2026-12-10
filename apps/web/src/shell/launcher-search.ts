import type { CrewMember } from "./crew-model.ts";
import { byRelevance } from "./files-model.ts";

export type LauncherTool = "settings" | "usage" | "help" | "quests" | "files" | "git" | "schedules";
export type NamedFileList = { projectId: string; projectName: string; paths: readonly string[] };
export type FileResult = { projectId: string; projectName: string; path: string };
export type LauncherResult = { kind: "goblin"; member: CrewMember & { chatId: string } } | { kind: "file"; file: FileResult } | { kind: LauncherTool } | { kind: "away-report" };

export const SUGGESTION_COUNT = 3;
export const FILE_RESULT_COUNT = 5;
const FILE_SEARCH_MIN_LENGTH = 2;
const TOOL_WORDS: readonly { kind: LauncherTool; words: string }[] = [
  { kind: "settings", words: "settings theme night light classic workspace agents accounts keys updates storage playbooks connectors environment" },
  { kind: "usage", words: "usage context spend plans tokens" },
  { kind: "help", words: "help shortcuts keys" },
  { kind: "quests", words: "quests stages checks rules evidence" },
  { kind: "files", words: "files folders pictures images browse" },
  { kind: "git", words: "git changes diff history commits merge ship pull branch" },
  { kind: "schedules", words: "schedules scheduled asks recurring timed repeat later" },
];
const AWAY_REPORT_WORDS = "away report return decided while you were away";

function hasSession(member: CrewMember): member is CrewMember & { chatId: string } {
  return member.chatId !== null;
}

function matches(member: CrewMember, query: string): boolean {
  return [member.title, member.goblinName ?? "", member.roleName, member.repository ?? "", member.harness ?? ""].some((field) => field.toLowerCase().includes(query));
}

export function launcherResults(
  query: string,
  crew: readonly CrewMember[],
  everyone: readonly CrewMember[],
  files: readonly FileResult[] = [],
  hasAwayReport = false,
): LauncherResult[] {
  const search = query.trim().toLowerCase();
  const goblin = (member: CrewMember & { chatId: string }): LauncherResult => ({ kind: "goblin", member });
  if (!search) return crew.slice(0, SUGGESTION_COUNT).filter(hasSession).map(goblin);
  const found: LauncherResult[] = [
    ...everyone
      .filter(hasSession)
      .filter((member) => matches(member, search))
      .map(goblin),
    ...files.map((file): LauncherResult => ({ kind: "file", file })),
  ];
  for (const tool of TOOL_WORDS) {
    if (tool.words.includes(search)) found.push({ kind: tool.kind });
  }
  if (hasAwayReport && AWAY_REPORT_WORDS.includes(search)) found.push({ kind: "away-report" });
  return found;
}

export function isFileSearch(query: string): boolean {
  return query.trim().length >= FILE_SEARCH_MIN_LENGTH;
}

export function fileResults(query: string, lists: readonly NamedFileList[]): FileResult[] {
  if (!isFileSearch(query)) return [];
  const search = query.trim().toLowerCase();
  const relevance = byRelevance(search);
  return lists
    .flatMap((list) => list.paths.filter((path) => path.toLowerCase().includes(search)).map((path) => ({ projectId: list.projectId, projectName: list.projectName, path })))
    .sort((a, b) => relevance(a.path, b.path))
    .slice(0, FILE_RESULT_COUNT);
}
