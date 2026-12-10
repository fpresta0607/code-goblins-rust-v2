import type { Ceiling, DecisionModel, ModelCard, ModelView, ProjectGrant, SettingsChange } from "../decision-model-api.ts";
import { formatDay, formatFinished } from "./figure-format.ts";
import type { Name, Phrase } from "./phrase.ts";

export const CAP_STEPS: readonly number[] = [0, 10, 25, 50, 100, 200, 500, 1000];
/** The engine's own cap before the owner changes it. */
export const DEFAULT_DAILY_CAP = 200;
export const CEILING_STEPS: readonly number[] = [0.1, 0.25, 0.5, 1, 2, 5, 10, 25, 50, 100, 250, 1000];

export type Direction = "down" | "up";

export type ListedLine = { phrase: Phrase; list: readonly Name[] };
export type CardChange = ListedLine & { kind: "model" | "keep" | "cap" | "sent" | "stopped" | "none"; isOverCeiling?: boolean };

const NO_VISIBLE_MARK = /[\u034f\u200b-\u200d\u2800\u3164\ufe00-\ufe0f\u{e0100}-\u{e01ef}]/gu;
const SPACE_RUN = /[ \u00a0]+/g;

function readsAs(name: string): string {
  return name.replace(NO_VISIBLE_MARK, "").replace(SPACE_RUN, " ").trim();
}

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
  const { uncertain, spent, worst_case_per_call: worstCase, worst_case_per_day: worstDay, is_spend_bounded: isSpendBounded, frees_at_ms: freesAt } = model.window;
  return [
    "in 24 hours",
    uncertain > 0 ? `${uncertain} uncertain` : null,
    spent === undefined ? null : `${engineMoney(spent, currency)} spent`,
    worstCase === undefined ? null : `at most ${engineMoney(worstCase, currency)} a call`,
    worstDay === undefined ? null : `at most ${engineMoney(worstDay, currency)} a day`,
    isSpendBounded ? null : "spend not bounded in money",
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

export function providerName(model: DecisionModel): Name | null {
  return model.provider ? { name: model.provider.name } : null;
}

export function projectNames(projects: readonly ProjectGrant[]): ReadonlyMap<string, Name> {
  return new Map(
    projects.map((project) => {
      const isAlike = projects.some((other) => other.id !== project.id && readsAs(other.name) === readsAs(project.name));
      return [project.id, isAlike ? { name: project.name, tell: project.id } : { name: project.name }];
    }),
  );
}

export function grantedProjects(model: DecisionModel): Name[] {
  const names = projectNames(model.projects);
  return model.projects.flatMap((project) => {
    const name = names.get(project.id);
    return project.may_send && name ? [name] : [];
  });
}

export function briefsSent(projects: readonly Name[], provider: Name | null): ListedLine {
  const to = provider ?? "its provider";
  const [only] = projects;
  if (projects.length === 1 && only) return { phrase: ["Briefs from ", only, " will be sent to ", to], list: [] };
  return { phrase: ["Briefs will be sent to ", to, " from"], list: projects };
}

export function briefsStopped(projects: readonly Name[]): ListedLine {
  const [only] = projects;
  if (projects.length === 1 && only) return { phrase: ["Briefs from ", only, " will no longer be sent"], list: [] };
  return { phrase: ["Briefs will no longer be sent from"], list: projects };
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
  const inUse = model.model;
  if (modelId !== undefined && modelId === inUse?.id && !inUse.is_owner_choice) changes.push({ kind: "keep", phrase: ["Keeps ", { name: inUse.name }, " as your choice"], list: [] });
  if (modelId !== undefined && modelId !== inUse?.id) {
    const proposed = model.choices.find((choice) => choice.id === modelId);
    const current: Name | string = inUse ? { name: inUse.name } : "no model";
    const price = proposed === undefined ? "price not known" : proposed.input_price === undefined ? "no price listed" : priceWords(proposed, priceCurrency(model));
    changes.push({ kind: "model", phrase: [{ name: proposed?.name ?? modelId }, " in place of ", current, `, ${price}`], list: [], isOverCeiling: proposed?.is_over_ceiling ?? false });
  }
  if (cap !== undefined && cap !== model.daily_cap) changes.push({ kind: "cap", phrase: [`At most ${cap} calls in 24 hours, now ${model.daily_cap}`], list: [] });
  const names = projectNames(model.projects);
  const nameOf = (id: string): Name => names.get(id) ?? { name: id };
  const granted = model.projects.filter((project) => project.may_send).map((project) => project.id);
  const added = projectIds.filter((id) => !granted.includes(id)).map(nameOf);
  const removed = granted.filter((id) => !projectIds.includes(id)).map(nameOf);
  if (added.length > 0) changes.push({ kind: "sent", ...briefsSent(added, providerName(model)) });
  if (removed.length > 0) changes.push({ kind: "stopped", ...briefsStopped(removed) });
  return changes.length > 0 ? changes : [{ kind: "none", phrase: ["Nothing would change"], list: [] }];
}
