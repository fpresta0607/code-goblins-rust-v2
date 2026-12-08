import type { CrewMember } from "./crew-model.ts";

export type LauncherResult = { kind: "goblin"; member: CrewMember & { chatId: string } } | { kind: "settings" };

export const SUGGESTION_COUNT = 3;
const SETTINGS_WORDS = "settings theme night light classic workspace";

function hasSession(member: CrewMember): member is CrewMember & { chatId: string } {
  return member.chatId !== null;
}

function matches(member: CrewMember, query: string): boolean {
  return [member.title, member.roleName, member.repository ?? "", member.harness ?? ""].some((field) => field.toLowerCase().includes(query));
}

/** What the launcher lists under its tools: a few goblins from active work,
 * every goblin on request, or whatever the search finds among goblins and settings. */
export function launcherResults(query: string, crew: readonly CrewMember[], everyone: readonly CrewMember[], isListingAll: boolean): LauncherResult[] {
  const search = query.trim().toLowerCase();
  const goblin = (member: CrewMember & { chatId: string }): LauncherResult => ({ kind: "goblin", member });
  if (!search) return (isListingAll ? everyone : crew.slice(0, SUGGESTION_COUNT)).filter(hasSession).map(goblin);
  const found: LauncherResult[] = everyone
    .filter(hasSession)
    .filter((member) => matches(member, search))
    .map(goblin);
  if (SETTINGS_WORDS.includes(search)) found.push({ kind: "settings" });
  return found;
}
