import { z } from "zod";
import type { GoblinContext } from "./settings-api";

const chatUsageSchema = z.object({
  turn_id: z.string(),
  used: z.number().int().min(0),
  size: z.number().int().positive(),
  cost: z.object({ amount: z.number().min(0), currency: z.string().min(1) }).optional(),
  reported_at_ms: z.number(),
});
export type ChatUsage = z.infer<typeof chatUsageSchema>;

const chatCompactionSchema = z.object({ turn_id: z.string(), compacted_at_ms: z.number().int().positive() });

export function readChatUsage(usage: unknown): ChatUsage | null {
  const parsed = chatUsageSchema.safeParse(usage);
  return parsed.success ? parsed.data : null;
}

type ContextOwner = { chatId: string; quest: string; goblinName: string; persona: string };

export function chatContext(owner: ContextOwner, usage: unknown, compaction?: unknown): GoblinContext | null {
  const reported = readChatUsage(usage);
  if (!reported || !owner.quest || !owner.goblinName) return null;
  const compacted = chatCompactionSchema.safeParse(compaction);
  const compactedAt = compacted.success ? { compacted_at_ms: compacted.data.compacted_at_ms } : {};
  const cost = reported.cost && /^[A-Za-z]{3}$/.test(reported.cost.currency) ? { cost: { amount: reported.cost.amount, currency: reported.cost.currency.toUpperCase() } } : {};
  return { chat_id: owner.chatId, quest: owner.quest, goblin_name: owner.goblinName, persona: owner.persona, window_tokens: reported.size, used_tokens: reported.used, parts: [], ...cost, ...compactedAt };
}
