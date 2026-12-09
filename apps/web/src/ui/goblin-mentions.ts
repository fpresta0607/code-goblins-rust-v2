import type { SlashItem } from "./slash-menu";

export type MentionGoblin = { chatId: string; name: string; quest: string; persona: string };

export function goblinMentionItems(goblins: readonly MentionGoblin[], query: string): SlashItem[] {
  const isNamed = (goblin: MentionGoblin) => goblin.name.toLowerCase().startsWith(query);
  const isHeld = (goblin: MentionGoblin) => goblin.name.toLowerCase().includes(query) || goblin.quest.toLowerCase().includes(query);
  const named = goblins.filter(isNamed);
  const holding = goblins.filter((goblin) => !isNamed(goblin) && isHeld(goblin));
  return [...named, ...holding].map((goblin) => ({ id: `goblin:${goblin.chatId}`, persona: goblin.persona, name: goblin.name, detail: goblin.quest }));
}
