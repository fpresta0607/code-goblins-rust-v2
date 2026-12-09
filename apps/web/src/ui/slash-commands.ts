import type { AgentCommand } from "../stream-items.ts";
import type { SlashItem } from "./slash-menu";

export function slashQuery(draft: string): string | null {
  const typed = /^\/(\S*)$/.exec(draft);
  return typed ? typed[1].toLowerCase() : null;
}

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

export function commandDraft(name: string): string {
  return `/${name} `;
}
