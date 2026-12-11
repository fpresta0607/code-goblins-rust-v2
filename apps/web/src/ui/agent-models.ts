import type { AgentDefaults, AgentModels } from "../settings-api";
import { formatMoney, formatTokens } from "./figure-format.ts";

type Model = AgentModels["models"][number];

export function modelHint(model: Model, currency: string | undefined): string {
  const parts: string[] = [];
  if (model.context_tokens !== undefined) parts.push(`${formatTokens(model.context_tokens)} context`);
  if (currency && model.input_price !== undefined) parts.push(`${formatMoney(model.input_price, currency)} in`);
  if (currency && model.output_price !== undefined) parts.push(`${formatMoney(model.output_price, currency)} out`);
  return parts.join(", ");
}

export function choiceName(choices: readonly { id: string; name: string }[], id: string | undefined): string {
  if (id === undefined) return "Agent's own";
  return choices.find((choice) => choice.id === id)?.name ?? id;
}

export function withDefault(models: AgentModels, part: keyof AgentDefaults, value: string | null): AgentDefaults {
  const current: AgentDefaults = { model: models.defaults.model ?? null, effort: models.defaults.effort ?? null };
  return { ...current, [part]: value };
}
