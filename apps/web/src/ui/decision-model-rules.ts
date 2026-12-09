import type { Ceiling, DecisionModel, ModelCard, ModelView, ProjectGrant, SettingsChange } from "../decision-model-api.ts";
import { formatDay, formatFinished } from "./figure-format.ts";

export const CAP_STEPS: readonly number[] = [0, 10, 25, 50, 100, 200, 500, 1000];
export const CEILING_STEPS: readonly number[] = [0.1, 0.25, 0.5, 1, 2, 5, 10, 25, 50, 100, 250, 1000];

export type Direction = "down" | "up";

export type CardChange = { kind: "model" | "cap" | "sent" | "stopped" | "none"; text: string; isOverCeiling?: boolean };

const LIST = new Intl.ListFormat("en", { style: "long", type: "conjunction" });

function stepFrom(steps: readonly number[], value: number, direction: Direction): number | undefined {
  return direction === "down" ? steps.filter((step) => step < value).at(-1) : steps.find((step) => step > value);
}

export function nextCap(cap: number, direction: Direction): number | null {
  return stepFrom(CAP_STEPS, cap, direction) ?? null;
}

export function nextCeiling(ceiling: Ceiling | null, direction: Direction, currency: string | null): { ceiling: Ceiling | null } | null {
  if (ceiling === null) {
    const top = CEILING_STEPS.at(-1);
    return direction === "down" && currency !== null && top !== undefined ? { ceiling: { per_million: top, currency } } : null;
  }
  const step = stepFrom(CEILING_STEPS, ceiling.per_million, direction);
  if (step !== undefined) return { ceiling: { per_million: step, currency: ceiling.currency } };
  return direction === "up" ? { ceiling: null } : null;
}

export function engineAmount(amount: number): string {
  const text = String(amount);
  return text.includes("e") ? amount.toFixed(20).replace(/\.?0+$/, "") : text;
}

export function engineMoney(amount: number, currency: string | null): string {
  return currency === null ? engineAmount(amount) : `${engineAmount(amount)} ${currency}`;
}

export function priceCurrency(model: DecisionModel): string | null {
  return model.price_list?.currency ?? null;
}

export function priceWords(choice: ModelView, currency: string | null): string {
  if (choice.input_price === undefined || choice.output_price === undefined) return "No price listed";
  const unit = currency === null ? "per million" : `per million ${currency}`;
  return `${engineAmount(choice.input_price)} in, ${engineAmount(choice.output_price)} out ${unit}`;
}

export function ceilingName(ceiling: Ceiling | null): string {
  return ceiling === null ? "No ceiling" : `${engineMoney(ceiling.per_million, ceiling.currency)} ceiling`;
}

export function callsName(model: DecisionModel): string {
  return `${model.window.calls} of ${model.daily_cap} calls`;
}

export function callsDetail(model: DecisionModel, timeZone?: string): string {
  const currency = priceCurrency(model);
  const { uncertain, spent, worst_case_per_call: worstCase, frees_at_ms: freesAt } = model.window;
  return [
    "in 24 hours",
    uncertain > 0 ? `${uncertain} uncertain` : null,
    spent === undefined ? null : `${engineMoney(spent, currency)} spent`,
    worstCase === undefined ? null : `at most ${engineMoney(worstCase, currency)} a call`,
    freesAt === undefined ? null : `frees ${formatFinished(freesAt, "en-US", timeZone)}`,
  ]
    .filter((part) => part !== null)
    .join(", ");
}

export function grantedDetail(project: ProjectGrant, timeZone?: string): string | undefined {
  if (!project.may_send || project.granted_by === undefined) return undefined;
  const by = project.granted_by === "owner" ? "granted by you" : "granted by the V1 import";
  return project.granted_at_ms === undefined ? by : `${by}, ${formatDay(project.granted_at_ms, timeZone)}`;
}

export function grantedIds(model: DecisionModel, projectId: string, isGranted: boolean): string[] {
  const granted = model.projects.filter((project) => project.may_send && project.id !== projectId).map((project) => project.id);
  return isGranted ? model.projects.filter((project) => project.id === projectId || granted.includes(project.id)).map((project) => project.id) : granted;
}

export function providerOf(model: DecisionModel): string {
  return model.provider?.name ?? "its provider";
}

export function sentLine(projectNames: readonly string[], provider: string): string {
  return `Briefs from ${LIST.format(projectNames)} will be sent to ${provider}`;
}

export function grantedNames(model: DecisionModel): string[] {
  return model.projects.filter((project) => project.may_send).map((project) => project.name);
}

export function settingsChange(model: DecisionModel, patch: Partial<Pick<SettingsChange, "enabled" | "model_id" | "daily_cap">>): SettingsChange {
  const ownChoice = model.model?.is_owner_choice ? model.model.id : null;
  return {
    revision: model.revision,
    enabled: patch.enabled ?? model.enabled,
    provider_id: model.provider?.id ?? null,
    model_id: patch.model_id === undefined ? ownChoice : patch.model_id,
    daily_cap: patch.daily_cap ?? model.daily_cap,
    confidence_floor: model.confidence_floor,
    uses: model.uses,
    lane_may_go_down: model.lane_may_go_down,
  };
}

export function failureMoment(at: number, timeZone?: string): string {
  return `Last failure ${formatFinished(at, "en-US", timeZone)}`;
}

export function cardChanges(card: ModelCard, model: DecisionModel): CardChange[] {
  const changes: CardChange[] = [];
  const { model_id: modelId, daily_cap: cap, project_ids: projectIds } = card.changes;
  if (modelId !== undefined && modelId !== model.model?.id) {
    const proposed = model.choices.find((choice) => choice.id === modelId);
    const current = model.model?.name ?? "no model";
    changes.push({ kind: "model", text: `${proposed?.name ?? modelId} in place of ${current}`, isOverCeiling: proposed?.is_over_ceiling ?? false });
  }
  if (cap !== undefined && cap !== model.daily_cap) changes.push({ kind: "cap", text: `At most ${cap} calls in 24 hours, now ${model.daily_cap}` });
  const nameOf = (id: string) => model.projects.find((project) => project.id === id)?.name ?? id;
  const granted = model.projects.filter((project) => project.may_send).map((project) => project.id);
  const added = projectIds.filter((id) => !granted.includes(id)).map(nameOf);
  const removed = granted.filter((id) => !projectIds.includes(id)).map(nameOf);
  if (added.length > 0) changes.push({ kind: "sent", text: sentLine(added, providerOf(model)) });
  if (removed.length > 0) changes.push({ kind: "stopped", text: `Briefs from ${LIST.format(removed)} will no longer be sent` });
  return changes.length > 0 ? changes : [{ kind: "none", text: "Nothing would change" }];
}
