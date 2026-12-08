import { z } from "zod";
import type { GoblinContext } from "./settings-api";

/** The context window and cost an agent last reported for a conversation. They are the agent's own
 * figures, copied onto the chat record by the controller, not a bill and not a quota. */
const chatUsageSchema = z.object({
  turn_id: z.string(),
  used: z.number().int().min(0),
  size: z.number().int().positive(),
  cost: z.object({ amount: z.number().min(0), currency: z.string().min(1) }).optional(),
  reported_at_ms: z.number(),
});
export type ChatUsage = z.infer<typeof chatUsageSchema>;

/** A chat record's usage, or null where the agent has reported none or the record is not one this build reads. */
export function readChatUsage(usage: unknown): ChatUsage | null {
  const parsed = chatUsageSchema.safeParse(usage);
  return parsed.success ? parsed.data : null;
}

type ContextOwner = { chatId: string; quest: string; goblinName: string; persona: string };

/** A conversation's reported usage as the context gauge and the Usage tile read it.
 * The agent reports no breakdown of what fills the window and no compaction point, so neither is shown. */
export function chatContext(owner: ContextOwner, usage: unknown): GoblinContext | null {
  const reported = readChatUsage(usage);
  if (!reported || !owner.quest || !owner.goblinName) return null;
  // Money is shown only in a currency the figures can be formatted in.
  const cost = reported.cost && /^[A-Za-z]{3}$/.test(reported.cost.currency) ? { cost: { amount: reported.cost.amount, currency: reported.cost.currency.toUpperCase() } } : {};
  return { chat_id: owner.chatId, quest: owner.quest, goblin_name: owner.goblinName, persona: owner.persona, window_tokens: reported.size, used_tokens: reported.used, parts: [], ...cost };
}
