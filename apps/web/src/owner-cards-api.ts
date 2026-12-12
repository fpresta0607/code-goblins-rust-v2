import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { createRequester } from "./client.ts";
import { byteLength, isPlainLine } from "./overlap-api.ts";

export const MAX_CARDS = 64;
export const MAX_TEXT_BYTES = 240;
export const MAX_LINE_BYTES = 2048;
export const MAX_ADDRESS_BYTES = 4096;
export const MAX_AGENT_NAME_BYTES = 256;

const HIDING = /[\u00ad\u034f\u061c\u115f\u1160\u17b4\u17b5\u180b-\u180e\u200b-\u200f\u202a-\u202e\u2028\u2029\u2060-\u206f\u3164\ufe00-\ufe0f\ufeff\uffa0\ufff9-\ufffb]/;
const OTHER_SPACE = /[^\S ]/;
const STACKED_MARKS = /\p{M}{4}/u;

export function isShownText(text: string, maxBytes: number): boolean {
  return isPlainLine(text, maxBytes) && !HIDING.test(text) && !OTHER_SPACE.test(text) && !STACKED_MARKS.test(text);
}

const id = z.string().regex(/^(?!\.{1,2}$)[A-Za-z0-9_.-]{1,128}$/);
const time = z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER);
const shown = (maxBytes: number) => z.string().refine((text) => isShownText(text, maxBytes));
const line = shown(MAX_LINE_BYTES);

const askerSchema = z.discriminatedUnion("role", [
  z.object({ role: z.literal("ceo"), chat_id: id }).strict(),
  z.object({ role: z.literal("goblin"), chat_id: id, task_id: id.optional() }).strict(),
]);
export type Asker = z.infer<typeof askerSchema>;

const signInCardSchema = z
  .object({
    kind: z.literal("sign_in"),
    id,
    agent_id: id,
    agent_name: shown(MAX_AGENT_NAME_BYTES),
    account: id,
    cause: z.enum(["not_signed_in", "expired"]),
    version: z.string().regex(/^[A-Za-z0-9._+-]{1,64}$/).optional(),
    reason: line.optional(),
    session_id: id.optional(),
    created_at_ms: time,
  })
  .strict();
export type SignInCard = z.infer<typeof signInCardSchema>;

const keyNeedSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("provider_key"), provider: id, provider_name: shown(MAX_AGENT_NAME_BYTES) }).strict(),
  z.object({ kind: z.literal("project_secret"), variable: z.string().regex(/^[A-Za-z_][A-Za-z0-9_]{0,127}$/), agent_ids: boundedArray(id, 65) }).strict(),
]);

const keyCardSchema = z
  .object({
    kind: z.literal("key"),
    id,
    project_id: id,
    asked_by: askerSchema,
    need: keyNeedSchema,
    receives: z.string().refine((text) => isPlainLine(text, MAX_LINE_BYTES)),
    why: shown(MAX_TEXT_BYTES),
    created_at_ms: time,
  })
  .strict();
export type KeyCard = z.infer<typeof keyCardSchema>;

const budgetCardSchema = z
  .object({
    kind: z.enum(["budget_spent", "missing_acceptance_checks"]),
    id,
    task_id: id,
    project_id: id,
    title: shown(MAX_LINE_BYTES),
    tier: z.enum(["mechanical", "standard", "deep", "critical"]).optional(),
    repairs: z.number().int().nonnegative().max(1000),
    why: shown(MAX_TEXT_BYTES),
    created_at_ms: time,
  })
  .strict();
export type BudgetCard = z.infer<typeof budgetCardSchema>;

const isHttpsOf = (url: string, host: string) => {
  const parsed = URL.canParse(url) ? new URL(url) : null;
  return parsed?.protocol === "https:" && parsed.hostname === host;
};

const askSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("field"), title: line.optional(), receives: line }).strict(),
  z.object({ kind: z.literal("address"), url: z.string().refine((url) => isPlainLine(url, MAX_ADDRESS_BYTES)), host: line }).strict(),
]);

const elicitationCardSchema = z
  .object({
    kind: z.literal("elicitation"),
    id,
    agent_id: id,
    agent_name: shown(MAX_AGENT_NAME_BYTES),
    account: id,
    message: z.string().refine((text) => text === "" || isShownText(text, MAX_LINE_BYTES)),
    ask: askSchema,
    created_at_ms: time,
  })
  .strict()
  .refine(({ ask }) => ask.kind === "field" || isHttpsOf(ask.url, ask.host));
export type ElicitationCard = z.infer<typeof elicitationCardSchema>;
export type ElicitationAnswer = { action: "accept"; value?: string } | { action: "decline" } | { action: "cancel" };

const questTitle = z.string()
  .refine((title) => byteLength(title) <= MAX_LINE_BYTES && !title.includes("\0") && title.trim() !== "")
  .transform((title) => title.replace(/\p{White_Space}+/gu, " ").replace(/[\p{Cc}\p{Cf}\p{Default_Ignorable_Code_Point}]/gu, "").trim() || "Untitled quest")
  .pipe(line);

const spendCardSchema = z
  .object({
    kind: z.literal("spend"),
    id,
    task_id: id,
    quest: questTitle,
    chat_id: id,
    agent_id: id,
    agent_name: shown(MAX_AGENT_NAME_BYTES),
    provider: id,
    provider_name: shown(MAX_AGENT_NAME_BYTES),
    model: shown(MAX_LINE_BYTES).optional(),
    model_name: shown(MAX_LINE_BYTES).optional(),
    input_price: z.number().min(0).optional(),
    output_price: z.number().min(0).optional(),
    price_list: z.object({ source: shown(MAX_AGENT_NAME_BYTES), dated_ms: time, currency: z.string().regex(/^[A-Z]{3}$/) }).strict().optional(),
    created_at_ms: time,
  })
  .strict();
export type SpendCard = z.infer<typeof spendCardSchema>;

const event = { id, created_at_ms: time };
const quest = { ...event, title: line, task_id: id };
const eventSchema = z.discriminatedUnion("kind", [
  z.object({ ...quest, kind: z.literal("review"), project_id: id, entry_id: id, head: z.string().regex(/^[0-9a-f]{40}(?:[0-9a-f]{24})?$/), gate_id: id, sha256: z.string().regex(/^[0-9a-f]{64}$/) }).strict(),
  z.object({ ...quest, kind: z.literal("shipped") }).strict(),
  z.object({ ...event, kind: z.literal("update_ready"), name: line, version: line }).strict(),
  z.object({ ...event, kind: z.literal("ceo_stopped"), state: z.enum(["failed", "cancelled", "uncertain"]) }).strict(),
]);
export type EventCard = z.infer<typeof eventSchema>;

const cardSchema = z.union([signInCardSchema, keyCardSchema, elicitationCardSchema, spendCardSchema, budgetCardSchema, eventSchema]);
const listedCardSchema = z.unknown().refine((value) => {
  if (!value || typeof value !== "object" || Array.isArray(value)) return true;
  let count = 0;
  for (const key in value) {
    if (Object.hasOwn(value, key) && ++count > 16) return false;
  }
  return true;
});
const cardIdentitySchema = z.object({ id: z.unknown(), kind: z.unknown(), created_at_ms: z.unknown() });

export type UnreadableCard = {
  kind: "unreadable";
  id: string;
  of: "sign_in" | "key" | "elicitation" | "spend" | "budget_spent" | "missing_acceptance_checks" | null;
  can_decline: boolean;
  created_at_ms: number;
};
export type OwnerCard = z.infer<typeof cardSchema> | UnreadableCard;

function readListed(value: unknown, index: number): OwnerCard {
  const read = cardSchema.safeParse(value);
  if (read.success) return read.data;
  const raw = cardIdentitySchema.safeParse(value).data ?? {};
  const named = id.safeParse(raw.id);
  const of = z.enum(["sign_in", "key", "elicitation", "spend", "budget_spent", "missing_acceptance_checks"]).safeParse(raw.kind).data ?? null;
  return {
    kind: "unreadable",
    id: named.success ? named.data : `unreadable-${index}`,
    of,
    can_decline: named.success && (of === "key" || of === "elicitation" || of === "spend"),
    created_at_ms: time.safeParse(raw.created_at_ms).data ?? 0,
  };
}

const approvalSchema = listedCardSchema.pipe(spendCardSchema.extend({ model: line }));
const approvalIdentity = z.object({ id, task_id: id });

function readApproval(value: unknown) {
  const read = approvalSchema.safeParse(value);
  if (read.success) return read.data;
  const identity = approvalIdentity.safeParse(value);
  return identity.success ? { kind: "unreadable" as const, ...identity.data } : null;
}

export function readCards(value: unknown) {
  const refusal = "The controller returned cards this screen does not understand.";
  const reply = z.object({
    cards: boundedArray(listedCardSchema, MAX_CARDS),
    spend_approvals: boundedArray(z.unknown(), MAX_CARDS).default([]),
  }).strict().safeParse(value);
  if (!reply.success) throw new Error(refusal);
  const cards = reply.data.cards.map(readListed);
  if (new Set(cards.map((card) => card.id)).size !== cards.length) throw new Error(refusal);
  const spendApprovals = reply.data.spend_approvals.map(readApproval).filter((approval) => approval !== null);
  return { cards, spendApprovals };
}

const segment = encodeURIComponent;

export function createOwnerCardsClient(token: string) {
  const request = createRequester(token);
  const decline = async (cardId: string) => {
    await request(`/cards/${segment(cardId)}/decline`, {});
  };
  const allow = async (cardId: string) => {
    await request(`/cards/${segment(cardId)}/allow`, {});
  };
  const answer = async (cardId: string, given: ElicitationAnswer) => {
    await request(`/cards/${segment(cardId)}/answer`, given);
  };
  return {
    cards: async (signal?: AbortSignal) => readCards(await request("/cards", undefined, signal)),
    acknowledge: (card: Exclude<EventCard, { kind: "review" }>) => decline(card.id),
    approveMerge: (card: Extract<EventCard, { kind: "review" }>) => request(`/projects/${segment(card.project_id)}/rules/decisions`, { sha256: card.sha256 }),
    declineKey: (card: KeyCard) => decline(card.id),
    allowSpend: (card: SpendCard) => allow(card.id),
    declineSpend: (card: SpendCard) => decline(card.id),
    withdrawSpend: (cardId: string) => request(`/cards/${segment(cardId)}/withdraw`, {}),
    answer: (card: ElicitationCard, given: ElicitationAnswer) => answer(card.id, given),
    dismiss: (card: UnreadableCard) => (card.of === "elicitation" ? answer(card.id, { action: "decline" }) : decline(card.id)),
  };
}
export type OwnerCardsClient = ReturnType<typeof createOwnerCardsClient>;
