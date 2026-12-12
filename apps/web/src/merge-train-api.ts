import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { createRequester } from "./client.ts";
import { byteLength, isPlainLine } from "./overlap-api.ts";

export const MAX_TITLE_BYTES = 256;
export const MAX_TEXT_BYTES = 1024;
export const MAX_ENTRIES = 120;
export const MAX_LANDING_ID_BYTES = 96;
export const MAX_BODY_BYTES = 64 * 1024;
export const MAX_EVIDENCE_BYTES = 4000;
export const MAX_STORED_TEXT_BYTES = 1024;
export const MAX_ARGUMENTS = 256;
export const MAX_ARGUMENT_BYTES = 4096;
export const MAX_DATE_MS = 8_640_000_000_000_000;

export const ENTRY_STATES = ["queued", "committing", "updating", "verifying", "shipping", "merging", "requested", "uncertain", "awaiting_owner", "landed", "failed", "removed"] as const;
export type EntryState = (typeof ENTRY_STATES)[number];

const ONLY_SPACES = /^ *$/;
const isBlankOrPlain = (text: string, maxBytes: number) => (ONLY_SPACES.test(text) ? byteLength(text) <= maxBytes : isPlainLine(text, maxBytes));

const id = z.string().regex(/^(?!\.{1,2}$)[A-Za-z0-9_.-]{1,128}$/);
const landingId = z.string().regex(new RegExp(`^(?!\\.{1,2}$)[A-Za-z0-9_.-]{1,${MAX_LANDING_ID_BYTES}}$`));
const count = z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER);
const position = count.min(1);
const time = z.number().int().nonnegative().max(MAX_DATE_MS);
const head = z.string().regex(/^[0-9a-f]{40}(?:[0-9a-f]{24})?$/);
const title = z.string().refine((text) => isPlainLine(text, MAX_TITLE_BYTES));
const text = z.string().refine((value) => isBlankOrPlain(value, MAX_TEXT_BYTES));
const bounded = (maxBytes: number) => z.string().refine((value) => byteLength(value) <= maxBytes);
const state = z.enum(ENTRY_STATES);
const lander = z.enum(["owner", "ceo"]);
const pullRequestUrl = z.string().refine((address) => address.startsWith("https://") && isPlainLine(address, MAX_TEXT_BYTES));
export const TRAIN_CHECKS = ["passed", "failed", "pending"] as const;

const trainEntrySchema = z
  .object({
    id: landingId,
    position,
    task_id: id,
    title,
    state,
    lander,
    head: head.nullable(),
    reason: text.nullable(),
    note: text.nullable(),
    deadline_ms: time.nullable(),
    pull_request_url: pullRequestUrl.nullable(),
    checks: z.enum(TRAIN_CHECKS),
  })
  .strict();
export type TrainEntry = z.infer<typeof trainEntrySchema> & { has_possible_merge?: boolean };

export const holdReason = z.string().refine((value) => isPlainLine(value, MAX_TEXT_BYTES));
const holdSchema = z
  .object({
    reason: holdReason,
    held_at_ms: time,
  })
  .strict();
export type Hold = z.infer<typeof holdSchema>;

const isAscending = (positions: readonly number[]) => positions.every((value, index) => index === 0 || positions[index - 1] < value);

const trainSchema = z
  .object({
    project_id: id,
    hold: holdSchema.nullable().default(null),
    entries: boundedArray(trainEntrySchema, MAX_ENTRIES),
    open_not_listed: count,
  })
  .strict()
  .refine(({ entries }) => new Set(entries.map((entry) => entry.id)).size === entries.length && isAscending(entries.map((entry) => entry.position)));
export type Train = Omit<z.infer<typeof trainSchema>, "entries"> & { entries: TrainEntry[] };

const resourcesSchema = z
  .object({ memory_bytes: count, cpu_slots: count, disk_bytes: count, max_processes: count, enforcement: z.enum(["admission_only", "required"]) })
  .strict();

const gateSchema = z
  .object({
    id: bounded(MAX_STORED_TEXT_BYTES),
    argv: boundedArray(bounded(MAX_ARGUMENT_BYTES), MAX_ARGUMENTS),
    resources: resourcesSchema,
    priority: z.number().int(),
    environment_digest: bounded(MAX_STORED_TEXT_BYTES),
  })
  .strict();

const storedEntrySchema = z
  .object({
    id: landingId,
    project_id: id,
    position,
    task_id: id,
    state,
    lander,
    installation_id: z.string().uuid().optional(),
    worktree_project_id: id,
    base: head.nullable(),
    round: count,
    updates: count,
    returned: z.boolean(),
    reviewed_fingerprint: bounded(MAX_STORED_TEXT_BYTES).nullable(),
    repair: bounded(MAX_BODY_BYTES).nullable(),
    branch: bounded(MAX_STORED_TEXT_BYTES),
    fingerprint: bounded(MAX_STORED_TEXT_BYTES),
    gate: gateSchema,
    title,
    body: bounded(MAX_BODY_BYTES),
    evidence: bounded(MAX_EVIDENCE_BYTES).nullable(),
    head: head.nullable(),
    gate_id: bounded(MAX_STORED_TEXT_BYTES).nullable(),
    reason: text.nullable(),
    away_decision: z.number().int().nullable(),
    note: text.nullable(),
    deadline_ms: time.nullable(),
    has_possible_merge: z.boolean(),
  })
  .strict();

export type Removal = Pick<TrainEntry, "id" | "state" | "reason" | "note" | "deadline_ms"> & { has_possible_merge: boolean };

export function readTrain(value: unknown, projectId: string): Train {
  const train = trainSchema.safeParse(value);
  if (!train.success || train.data.project_id !== projectId) throw new Error("The controller returned a merge train this screen does not understand.");
  return train.data;
}

export function readRemoval(value: unknown, entryId: string): Removal {
  const reply = z.object({ entry: storedEntrySchema }).strict().safeParse(value);
  if (!reply.success) throw new Error("The controller returned a removal this screen does not understand.");
  const { entry } = reply.data;
  if (entry.id !== entryId || entry.state !== "removed") throw new Error("The controller returned another entry than the one removed.");
  return { id: entry.id, state: entry.state, reason: entry.reason, note: entry.note, deadline_ms: entry.deadline_ms, has_possible_merge: entry.has_possible_merge };
}

export function createMergeTrainClient(token: string) {
  const request = createRequester(token);
  return {
    train: async (projectId: string, signal?: AbortSignal) => readTrain(await request(`/merge-train?project=${encodeURIComponent(projectId)}`, undefined, signal), projectId),
    setHold: async (projectId: string, reason: string | null) => {
      if (reason !== null && !holdReason.safeParse(reason).success) throw new Error("Enter a hold reason on one line of up to 1024 bytes.");
      const action = reason === null ? "release" : "hold";
      const response = await request(`/projects/${encodeURIComponent(projectId)}/merge-train/${action}`, reason === null ? {} : { reason });
      const reply = z.object({ hold: holdSchema.nullable() }).strict().safeParse(response);
      if (!reply.success || (reply.data.hold === null) !== (reason === null)) throw new Error("The controller did not confirm the train change.");
      return reply.data.hold;
    },
    remove: async (entryId: string) => readRemoval(await request(`/merge-train/${encodeURIComponent(entryId)}/remove`, {}), entryId),
  };
}
export type MergeTrainClient = ReturnType<typeof createMergeTrainClient>;
