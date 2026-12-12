import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { createRequester } from "./client.ts";
import { isPlainLine } from "./overlap-api.ts";

export const MAX_NAME_BYTES = 256;
export const MAX_MODEL_ID_BYTES = 256;
export const MAX_LANE_BYTES = 128;
export const MAX_ITEM_BYTES = 256;
export const MAX_SOURCE_BYTES = 256;
export const MAX_ROUTE_REASON_BYTES = 1024;
export const MAX_CARD_TEXT_BYTES = 8192;
export const MAX_CHOICES = 64;
export const MAX_PROJECTS = 512;
export const MAX_CARD_PROJECTS = 256;
export const MAX_CARDS = 8;
export const MAX_DECISIONS = 200;
export const MAX_STAGES = 8;
export const MAX_FALLBACK = 16;
export const MAX_TIER_RAISES = 16;
export const MAX_DAILY_CAP = 1000;
export const MAX_PRICE_PER_MILLION = 1000;
export const MAX_COUNT = 1_000_000;
export const MAX_MONEY = 1_000_000;

export const TASK_CLASSES = ["mechanical", "build", "debug", "scout", "review", "verification", "architecture", "migration", "deployment", "security", "rescue"] as const;
export const REASON_CODES = [
  "answered",
  "below_floor",
  "off",
  "not_granted",
  "no_key",
  "over_cap",
  "timeout",
  "unreachable",
  "key_rejected",
  "no_credit",
  "rate_limited",
  "http_error",
  "invalid_reply",
  "too_long",
  "previous_call_uncertain",
  "ask_held_secret",
  "ask_empty_or_long",
  "address_changed",
  "over_ceiling",
  "settings_changed",
] as const;
export const MODEL_STATES = ["off", "on", "needs_key", "needs_model", "needs_projects", "over_cap", "address_changed", "failing"] as const;
export const OUTCOMES = ["answered", "abstained", "failed", "uncertain", "not_asked"] as const;
export const EFFECTS = ["same", "raised", "lane_down", "kept_rules"] as const;
export const ROUTE_STAGES = ["plan", "implement", "repair", "review"] as const;
export const NEED_AXES = ["coding", "reasoning", "speed", "cost", "context", "tools"] as const;
export const EFFORTS = ["low", "medium", "high", "xhigh"] as const;
export const RAISED_BY = ["rules", "decision_model", "playbook", "risk_path", "gate"] as const;
export const CHECKING_TIERS = ["mechanical", "standard", "deep", "critical"] as const;

const id = z.string().regex(/^(?!\.{1,2}$)[A-Za-z0-9_.-]{1,128}$/);
const time = z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER);
const count = z.number().int().min(0).max(MAX_COUNT);
const money = z.number().finite().min(0).max(MAX_MONEY);
const price = z.number().finite().min(0).max(MAX_PRICE_PER_MILLION);
const share = z.number().finite().min(0).max(1);
const currency = z.string().regex(/^[A-Z]{3}$/);
const digest = z.string().regex(/^[0-9a-f]{64}$/);
const plainLine = (maxBytes: number) => z.string().refine((text) => isPlainLine(text, maxBytes));
const plainOrEmpty = (maxBytes: number) => z.string().refine((text) => text === "" || isPlainLine(text, maxBytes));
const NAME_HIDING = /[\u00ad\u061c\u180e\u2028\u2029\u2060-\u2064\ufeff]/;
const nameLine = (maxBytes: number) => z.string().refine((text) => isPlainLine(text, maxBytes) && !NAME_HIDING.test(text));
const name = nameLine(MAX_NAME_BYTES);
const modelId = nameLine(MAX_MODEL_ID_BYTES);
const lane = plainLine(MAX_LANE_BYTES);
const taskClass = z.enum(TASK_CLASSES);
const reasonCode = z.enum(REASON_CODES);
const tier = z.enum(CHECKING_TIERS);
const isUnique = (keys: readonly string[]) => new Set(keys).size === keys.length;

export type TaskClass = z.infer<typeof taskClass>;
export type ReasonCode = z.infer<typeof reasonCode>;

const modelViewSchema = z
  .object({
    id: modelId,
    name,
    protocol: z.enum(["chat_schema", "system_one"]),
    input_price: price.optional(),
    output_price: price.optional(),
    is_owner_choice: z.boolean(),
    is_over_ceiling: z.boolean(),
  })
  .strict()
  .refine((model) => (model.input_price === undefined) === (model.output_price === undefined));
export type ModelView = z.infer<typeof modelViewSchema>;

const ceilingSchema = z.object({ per_million: z.number().finite().positive().max(MAX_PRICE_PER_MILLION), currency }).strict();
export type Ceiling = z.infer<typeof ceilingSchema>;

const projectGrantSchema = z
  .object({
    id,
    name,
    may_send: z.boolean(),
    granted_by: z.enum(["owner", "v1_import"]).optional(),
    granted_at_ms: time.optional(),
  })
  .strict();
export type ProjectGrant = z.infer<typeof projectGrantSchema>;

const usesSchema = z.object({ kind: z.boolean(), triage: z.boolean() }).strict();

const decisionModelSchema = z
  .object({
    enabled: z.boolean(),
    revision: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER),
    state: z.enum(MODEL_STATES),
    provider: z.object({ id, name, key_is_set: z.boolean(), address_known: z.boolean() }).strict().nullable(),
    model: modelViewSchema.nullable(),
    choices: boundedArray(modelViewSchema, MAX_CHOICES),
    ceiling: ceilingSchema.nullable(),
    price_list: z.object({ source: plainLine(MAX_SOURCE_BYTES), dated_ms: time, currency }).strict().optional(),
    confidence_floor: z.number().finite().min(0.6).max(1),
    daily_cap: z.number().int().min(0).max(MAX_DAILY_CAP),
    window: z
      .object({
        calls: count,
        uncertain: count,
        spent: money.optional(),
        worst_case_per_call: money.optional(),
        worst_case_per_day: money.optional(),
        is_spend_bounded: z.boolean(),
        frees_at_ms: time.optional(),
      })
      .strict(),
    uses: usesSchema,
    lane_may_go_down: z.boolean(),
    projects: boundedArray(projectGrantSchema, MAX_PROJECTS),
    last_failure: z.object({ at_ms: time, reason: reasonCode }).strict().optional(),
    agreement: z.object({ days: count, answered: count, same_class: count, raised: count, lane_down: count }).strict().optional(),
  })
  .strict()
  .refine(({ choices, projects }) => isUnique(choices.map((choice) => choice.id)) && isUnique(projects.map((project) => project.id)));
export type DecisionModel = z.infer<typeof decisionModelSchema>;

const decisionSchema = z
  .object({
    call_id: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER),
    use: z.enum(["kind", "triage"]),
    item: plainLine(MAX_ITEM_BYTES),
    task_id: id.optional(),
    project_id: id,
    at_ms: time,
    model: modelId.nullable(),
    outcome: z.enum(OUTCOMES),
    proposed: nameLine(MAX_LANE_BYTES).optional(),
    confidence: share.optional(),
    reason: reasonCode,
    rules_class: taskClass.optional(),
    class: taskClass.optional(),
    effect: z.enum(EFFECTS).optional(),
    cost: money.optional(),
    cost_source: z.enum(["reported_tokens", "worst_case"]).optional(),
  })
  .strict();
export type Decision = z.infer<typeof decisionSchema>;

const cardSchema = z
  .object({
    id,
    at_ms: time,
    digest,
    text: plainLine(MAX_CARD_TEXT_BYTES),
    changes: z
      .object({
        model_id: modelId.optional(),
        daily_cap: z.number().int().min(0).max(MAX_DAILY_CAP).optional(),
        project_ids: boundedArray(id, MAX_CARD_PROJECTS).refine(isUnique),
      })
      .strict(),
  })
  .strict();
export type ModelCard = z.infer<typeof cardSchema>;

const needSchema = z.object({ axis: z.enum(NEED_AXES), need: share, model: share.nullable() }).strict();

const stageRouteSchema = z
  .object({
    stage: z.enum(ROUTE_STAGES),
    lane_wanted: lane,
    lane,
    agent: lane,
    model: modelId,
    effort: z.enum(EFFORTS).optional(),
    fallback: boundedArray(lane, MAX_FALLBACK),
    reason: plainOrEmpty(MAX_ROUTE_REASON_BYTES),
    needs: boundedArray(needSchema, NEED_AXES.length).refine((needs) => isUnique(needs.map((need) => need.axis))),
  })
  .strict();
export type StageRoute = z.infer<typeof stageRouteSchema>;

const tierRaiseSchema = z
  .object({ from: tier, to: tier, by: z.enum(RAISED_BY), reason: plainOrEmpty(MAX_ROUTE_REASON_BYTES) })
  .strict()
  .refine((raise) => CHECKING_TIERS.indexOf(raise.to) > CHECKING_TIERS.indexOf(raise.from));

const questRouteSchema = z
  .object({
    class: taskClass,
    class_by: z.enum(["rules", "decision_model", "playbook"]),
    rules_class: taskClass,
    decision: decisionSchema.optional(),
    stages: boundedArray(stageRouteSchema, MAX_STAGES).refine((stages) => isUnique(stages.map((stage) => stage.stage))),
    tier,
    tier_raises: boundedArray(tierRaiseSchema, MAX_TIER_RAISES),
  })
  .strict();
export type QuestRoute = z.infer<typeof questRouteSchema>;

export type SettingsChange = {
  revision: number;
  enabled: boolean;
  provider_id: string | null;
  model_id: string | null;
  daily_cap: number;
  confidence_floor: number;
  uses: { kind: boolean; triage: boolean };
  lane_may_go_down: boolean;
};

export function readDecisionModel(value: unknown): DecisionModel {
  const reply = z.object({ decision_model: decisionModelSchema }).strict().safeParse(value);
  if (!reply.success) throw new Error("The controller returned a decision model this screen does not understand.");
  return reply.data.decision_model;
}

export function readDecisions(value: unknown): readonly Decision[] {
  const reply = z
    .object({ decisions: boundedArray(decisionSchema, MAX_DECISIONS) })
    .strict()
    .safeParse(value);
  if (!reply.success) throw new Error("The controller returned decisions this screen does not understand.");
  return reply.data.decisions;
}

export function readCards(value: unknown): readonly ModelCard[] {
  const reply = z
    .object({ cards: boundedArray(cardSchema, MAX_CARDS) })
    .strict()
    .refine(({ cards }) => isUnique(cards.map((card) => card.id)))
    .safeParse(value);
  if (!reply.success) throw new Error("The controller returned proposals this screen does not understand.");
  return reply.data.cards;
}

export function readQuestRoute(value: unknown, taskId: string): QuestRoute {
  const reply = z.object({ route: questRouteSchema }).strict().safeParse(value);
  const decision = reply.success ? reply.data.route.decision : undefined;
  const isThisQuest = decision === undefined || (decision.use === "kind" && (decision.task_id ?? decision.item) === taskId);
  if (!reply.success || !isThisQuest) throw new Error("The controller returned a route this screen does not understand.");
  return reply.data.route;
}

const segment = encodeURIComponent;

export function createDecisionModelClient(token: string) {
  const request = createRequester(token);
  return {
    settings: async (signal?: AbortSignal) => readDecisionModel(await request("/decision-model", undefined, signal)),
    change: async (change: SettingsChange) => readDecisionModel(await request("/decision-model", change)),
    grant: async (revision: number, projectIds: readonly string[]) => readDecisionModel(await request("/decision-model/projects", { revision, project_ids: projectIds })),
    setCeiling: async (revision: number, ceiling: Ceiling | null) => readDecisionModel(await request("/decision-model/ceiling", { ceiling, revision })),
    decisions: async (limit: number, signal?: AbortSignal) => readDecisions(await request(`/decision-model/decisions?limit=${limit}`, undefined, signal)),
    cards: async (signal?: AbortSignal) => readCards(await request("/decision-model/cards", undefined, signal)),
    applyCard: async (card: ModelCard) => readDecisionModel(await request(`/decision-model/cards/${segment(card.id)}/apply`, { digest: card.digest })),
    declineCard: async (card: ModelCard) => readDecisionModel(await request(`/decision-model/cards/${segment(card.id)}/decline`, { digest: card.digest })),
    route: async (taskId: string, signal?: AbortSignal) => readQuestRoute(await request(`/tasks/${segment(taskId)}/route`, undefined, signal), taskId),
  };
}
export type DecisionModelClient = ReturnType<typeof createDecisionModelClient>;
export type DecisionModelLink = { client: DecisionModelClient; version: number; invalidate: () => void; wasServed: { current: boolean }; lastSettings: { current: DecisionModel | null } };
