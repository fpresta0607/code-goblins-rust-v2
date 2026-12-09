import type { CrewMember } from "./crew-model.ts";

export type LauncherTool = "settings" | "usage" | "help" | "quests";
export type LauncherResult = { kind: "goblin"; member: CrewMember & { chatId: string } } | { kind: LauncherTool };

export const SUGGESTION_COUNT = 3;
const TOOL_WORDS: readonly { kind: LauncherTool; words: string }[] = [
  { kind: "settings", words: "settings theme night light classic workspace agents accounts keys updates storage playbooks connectors environment" },
  { kind: "usage", words: "usage context spend plans tokens" },
  { kind: "help", words: "help shortcuts keys" },
  { kind: "quests", words: "quests stages checks rules evidence" },
];

function hasSession(member: CrewMember): member is CrewMember & { chatId: string } {
  return member.chatId !== null;
}

function matches(member: CrewMember, query: string): boolean {
  return [member.title, member.goblinName ?? "", member.roleName, member.repository ?? "", member.harness ?? ""].some((field) => field.toLowerCase().includes(query));
}

export function launcherResults(query: string, crew: readonly CrewMember[], everyone: readonly CrewMember[], isListingAll: boolean): LauncherResult[] {
  const search = query.trim().toLowerCase();
  const goblin = (member: CrewMember & { chatId: string }): LauncherResult => ({ kind: "goblin", member });
  if (!search) return (isListingAll ? everyone : crew.slice(0, SUGGESTION_COUNT)).filter(hasSession).map(goblin);
  const found: LauncherResult[] = everyone
    .filter(hasSession)
    .filter((member) => matches(member, search))
    .map(goblin);
  for (const tool of TOOL_WORDS) {
    if (tool.words.includes(search)) found.push({ kind: tool.kind });
  }
  return found;
}
