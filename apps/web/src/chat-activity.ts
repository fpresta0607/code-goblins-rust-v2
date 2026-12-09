import { z } from "zod";
import type { Chat } from "./workspace-api";

const MAX_STEP = 120;
const ACTIVE_TURN_STATES: readonly string[] = ["queued", "running", "cancelling"];

const chatActivitySchema = z.object({
  turn_id: z.string().min(1),
  label: z
    .string()
    .min(1)
    .max(MAX_STEP)
    .refine((label) => !/[\u0000-\u001f\u007f]/.test(label)),
  reported_at_ms: z.number().int().nonnegative(),
});

type ReportedStep = { turnId: string; label: string };

function reportedStep(chat: Pick<Chat, "turns" | "activity">): ReportedStep | null {
  const parsed = chatActivitySchema.safeParse(chat.activity);
  if (!parsed.success) return null;
  const turn = chat.turns.find((candidate) => candidate.id === parsed.data.turn_id);
  return turn && ACTIVE_TURN_STATES.includes(turn.state) ? { turnId: turn.id, label: parsed.data.label } : null;
}

export function currentStep(chat: Pick<Chat, "turns" | "activity">): string | null {
  return reportedStep(chat)?.label ?? null;
}

export function turnStep(chat: Pick<Chat, "turns" | "activity">, turnId: string): string | null {
  const step = reportedStep(chat);
  return step?.turnId === turnId ? step.label : null;
}
