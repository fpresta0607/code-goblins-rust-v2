import type { AgentCommand } from "../stream-items.ts";
import type { SlashItem } from "./slash-menu";

/** What follows a slash that starts the draft, while it is one word: the menu's search. Null when the draft is not a command. */
export function slashQuery(draft: string): string | null {
  const typed = /^\/(\S*)$/.exec(draft);
  return typed ? typed[1].toLowerCase() : null;
}

/** The commands an agent reported that match the search: names that start with it first, then names that contain it.
 * The agent does not say which are skills, so every one is drawn the same way. */
export function slashItems(commands: readonly AgentCommand[], query: string): SlashItem[] {
  const matching = commands.filter((command) => command.name.toLowerCase().includes(query));
  const startsWith = (command: AgentCommand) => command.name.toLowerCase().startsWith(query);
  return [...matching.filter(startsWith), ...matching.filter((command) => !startsWith(command))].map((command) => ({
    id: command.name,
    icon: "spark",
    name: `/${command.name}`,
    detail: command.description || command.inputHint,
  }));
}

/** The draft once a command is picked: the command, then room for its input. */
export function commandDraft(name: string): string {
  return `/${name} `;
}
