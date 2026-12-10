import type { AgentList } from "./agent-list";
import { SECTIONS, settingsSection, type SettingsSectionId } from "./settings-sections.ts";

export type SettingsEntry = {
  section: SettingsSectionId;
  target: string | null;
  name: string;
  words: string;
  isInMore?: boolean;
  isListedElsewhere?: boolean;
};

export const SETTINGS_ENTRIES: readonly SettingsEntry[] = SECTIONS.flatMap((section) => [
  { section: section.id, target: null, name: section.label, words: section.words },
  ...section.settings.map(({ target, name, words, isListedElsewhere }) => ({ section: section.id, target, name, words, isListedElsewhere })),
]);

export function agentEntries({ agents, more }: AgentList): SettingsEntry[] {
  const entry = (agent: { id: string; name: string }, isInMore: boolean): SettingsEntry => ({ section: "agents", target: `agent:${agent.id}`, name: agent.name, words: "agent", isInMore });
  return [...agents.map((agent) => entry(agent, false)), ...more.map((agent) => entry(agent, true))];
}

function rank(name: string, query: string): number {
  if (name === query) return 4;
  if (name.startsWith(query)) return 3;
  return name.includes(query) ? 2 : 1;
}

export function searchSettings(query: string, entries: readonly SettingsEntry[]): SettingsEntry[] {
  const search = query.trim().toLowerCase();
  if (!search) return [];
  const words = search.split(/\s+/);
  return entries
    .filter((entry) => {
      const text = `${entry.name} ${settingsSection(entry.section).label} ${entry.words}`.toLowerCase();
      return words.every((word) => text.includes(word));
    })
    .sort((left, right) => rank(right.name.toLowerCase(), search) - rank(left.name.toLowerCase(), search));
}
