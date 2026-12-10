import { z } from "zod";
import { createRequester } from "./client.ts";
import { byteLength, isPlainLine } from "./overlap-api.ts";

export const MAX_CARDS = 64;
export const MAX_ARGUMENTS = 32;
export const MAX_ARGUMENT_BYTES = 1024;
export const MAX_FOLDER_BYTES = 1024;
export const MAX_TEXT_BYTES = 240;
export const MAX_NOTE_BYTES = 500;
export const MAX_LINES = 12;
export const MAX_LINE_BYTES = 2048;
export const MAX_REASON_BYTES = 2048;
export const MAX_LIMIT = 1_000_000_000_000;
export const MAX_AGENT_NAME_BYTES = 256;

export const RUN_STATES = ["waiting", "starting", "running", "ended", "uncertain", "declined", "closed"] as const;
export type RunState = (typeof RUN_STATES)[number];

const HIDING = /[\u00ad\u034f\u061c\u115f\u1160\u17b4\u17b5\u180b-\u180e\u200b-\u200f\u202a-\u202e\u2028\u2029\u2060-\u206f\u3164\ufe00-\ufe0f\ufeff\uffa0\ufff9-\ufffb]/;
const OTHER_SPACE = /[^\S ]/;

export function isShownText(text: string, maxBytes: number): boolean {
  return isPlainLine(text, maxBytes) && !HIDING.test(text) && !OTHER_SPACE.test(text);
}

export function isToken(text: string, maxBytes: number): boolean {
  return isShownText(text, maxBytes) && text.trim() === text;
}

const id = z.string().regex(/^(?!\.{1,2}$)[A-Za-z0-9_.-]{1,128}$/);
const digest = z.string().regex(/^[0-9a-f]{64}$/);
const time = z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER);
const limit = z.number().int().positive().max(MAX_LIMIT);
const shown = (maxBytes: number) => z.string().refine((text) => isShownText(text, maxBytes));
const token = (maxBytes: number) => z.string().refine((text) => isToken(text, maxBytes));
const line = z.string().refine((text) => isPlainLine(text, MAX_LINE_BYTES));
const reason = z.string().refine((text) => text === "" || isPlainLine(text, MAX_REASON_BYTES));

const askerSchema = z.discriminatedUnion("role", [
  z.object({ role: z.literal("ceo"), chat_id: id }).strict(),
  z.object({ role: z.literal("goblin"), chat_id: id, task_id: id.optional() }).strict(),
]);
export type Asker = z.infer<typeof askerSchema>;

const endSchema = z.discriminatedUnion("how", [
  z.object({ how: z.literal("exited"), code: z.number().int().min(-2147483648).max(2147483647) }).strict(),
  z.object({ how: z.literal("signalled") }).strict(),
  z.object({ how: z.literal("time_limit"), seconds: limit }).strict(),
  z.object({ how: z.literal("output_limit"), bytes: limit }).strict(),
  z.object({ how: z.literal("not_started"), reason }).strict(),
  z.object({ how: z.literal("uncertain"), reason }).strict(),
]);
export type RunEnd = z.infer<typeof endSchema>;

const runCardSchema = z
  .object({
    kind: z.literal("run"),
    id,
    digest,
    project_id: id,
    folder: token(MAX_FOLDER_BYTES),
    program: token(MAX_FOLDER_BYTES),
    argv: z.array(token(MAX_ARGUMENT_BYTES)).min(1).max(MAX_ARGUMENTS),
    needs_typing: z.boolean(),
    why: shown(MAX_TEXT_BYTES),
    changes: shown(MAX_TEXT_BYTES),
    notice: shown(MAX_TEXT_BYTES),
    asked_by: askerSchema,
    limits: z.object({ seconds: limit, output_bytes: limit }).strict().optional(),
    state: z.enum(RUN_STATES),
    lines: z.array(line).max(MAX_LINES),
    session_id: id.optional(),
    end: endSchema.optional(),
    note: shown(MAX_NOTE_BYTES).optional(),
    pressed: z.object({ by: z.literal("owner"), client: id, at_ms: time, sends_output: z.boolean() }).strict().optional(),
    created_at_ms: time,
    updated_at_ms: time,
  })
  .strict()
  .refine((card) => card.needs_typing === (card.limits === undefined))
  .refine((card) => (card.end !== undefined) === (card.state === "ended" || card.state === "uncertain"));
export type RunCard = z.infer<typeof runCardSchema>;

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
  z.object({ kind: z.literal("project_secret"), variable: z.string().regex(/^[A-Za-z_][A-Za-z0-9_]{0,127}$/), agent_ids: z.array(id).min(1) }).strict(),
]);
export type KeyNeed = z.infer<typeof keyNeedSchema>;

const keyCardSchema = z
  .object({
    kind: z.literal("key"),
    id,
    project_id: id,
    asked_by: askerSchema,
    need: keyNeedSchema,
    receives: line,
    why: shown(MAX_TEXT_BYTES),
    created_at_ms: time,
  })
  .strict();
export type KeyCard = z.infer<typeof keyCardSchema>;

const isHttpsOf = (url: string, host: string) => {
  const parsed = URL.canParse(url) ? new URL(url) : null;
  return parsed?.protocol === "https:" && parsed.hostname === host;
};

const askSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("field"), label: line }).strict(),
  z.object({ kind: z.literal("address"), url: line, host: line }).strict(),
]);

const elicitationCardSchema = z
  .object({
    kind: z.literal("elicitation"),
    id,
    agent_id: id,
    agent_name: shown(MAX_AGENT_NAME_BYTES),
    account: id,
    message: reason,
    ask: askSchema,
    created_at_ms: time,
  })
  .strict()
  .refine(({ ask }) => ask.kind === "field" || isHttpsOf(ask.url, ask.host));
export type ElicitationCard = z.infer<typeof elicitationCardSchema>;
export type ElicitationAnswer = { action: "accept"; value?: string } | { action: "decline" } | { action: "cancel" };

const cardSchema = z.union([runCardSchema, signInCardSchema, keyCardSchema, elicitationCardSchema]);
export type OwnerCard = z.infer<typeof cardSchema>;

export function readCards(value: unknown): readonly OwnerCard[] {
  const reply = z
    .object({ cards: z.array(cardSchema).max(MAX_CARDS) })
    .strict()
    .refine(({ cards }) => new Set(cards.map((card) => card.id)).size === cards.length)
    .safeParse(value);
  if (!reply.success) throw new Error("The controller returned cards this screen does not understand.");
  return reply.data.cards;
}

export function readCard(value: unknown, cardId: string): OwnerCard {
  const reply = z.object({ card: cardSchema }).strict().safeParse(value);
  if (!reply.success || reply.data.card.id !== cardId) throw new Error("The controller returned a card this screen does not understand.");
  return reply.data.card;
}

export function readRunCard(value: unknown, cardId: string): RunCard {
  const card = readCard(value, cardId);
  if (card.kind !== "run") throw new Error("The controller returned a card this screen does not understand.");
  return card;
}

export function isCleanEnd(card: RunCard): boolean {
  return card.state === "ended" && card.end?.how === "exited" && card.end.code === 0;
}

export function isRunWaiting(card: RunCard): boolean {
  return card.state === "waiting" || card.state === "uncertain" || (card.state === "ended" && !isCleanEnd(card));
}

export function noteIsSendable(note: string): boolean {
  const trimmed = note.trim();
  return trimmed === "" || (isShownText(trimmed, MAX_NOTE_BYTES) && byteLength(trimmed) <= MAX_NOTE_BYTES);
}

const segment = encodeURIComponent;

export function createOwnerCardsClient(token: string) {
  const request = createRequester(token);
  return {
    cards: async (signal?: AbortSignal) => readCards(await request("/cards", undefined, signal)),
    run: async (card: RunCard, client: string, sendsOutput: boolean) =>
      readRunCard(await request(`/cards/${segment(card.id)}/run`, { digest: card.digest, client, send_output: sendsOutput }), card.id),
    decline: async (card: RunCard, note: string) => readRunCard(await request(`/cards/${segment(card.id)}/decline`, { digest: card.digest, note: note.trim() }), card.id),
    answer: async (card: ElicitationCard, given: ElicitationAnswer) => {
      await request(`/cards/${segment(card.id)}/answer`, given);
    },
    done: async (card: RunCard) => {
      await request(`/cards/${segment(card.id)}/done`, { digest: card.digest });
    },
  };
}
export type OwnerCardsClient = ReturnType<typeof createOwnerCardsClient>;
