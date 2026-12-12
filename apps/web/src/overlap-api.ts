import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { createRequester } from "./client.ts";

export const MAX_REASON_BYTES = 512;
export const MAX_PATH_BYTES = 4096;
export const MAX_FILES = 512;
export const MAX_RANGES = 64;
export const MAX_REPORTED = 256;
export const MAX_OVERLAPS = 512;
export const MAX_LINE = 10_000_000;
export const MAX_MARGIN_LINES = 1000;

const HIDDEN_CHARACTERS = /[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/;
const ENCODER = new TextEncoder();

export function byteLength(text: string): number {
  return ENCODER.encode(text).length;
}

export function isPlainLine(text: string, maxBytes: number): boolean {
  return text.trim() !== "" && byteLength(text) <= maxBytes && !HIDDEN_CHARACTERS.test(text);
}

export function decisionReason(text: string): string | null {
  const reason = text.trim();
  return isPlainLine(reason, MAX_REASON_BYTES) ? reason : null;
}

const id = z.string().regex(/^(?!\.{1,2}$)[A-Za-z0-9_.-]{1,128}$/);
const time = z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER);
const plainLine = (maxBytes: number) => z.string().refine((text) => isPlainLine(text, maxBytes));
const reason = plainLine(MAX_REASON_BYTES);
const path = plainLine(MAX_PATH_BYTES);

const lineRangeSchema = z.object({ first_line: z.number().int().min(1).max(MAX_LINE), line_count: z.number().int().min(0).max(MAX_LINE) }).strict();
export type LineRange = z.infer<typeof lineRangeSchema>;
const lines = boundedArray(lineRangeSchema, MAX_RANGES);

export const assignmentSchema = z.discriminatedUnion("choice", [
  z.object({ choice: z.literal("new"), behind: z.null().optional(), reason }).strict(),
  z.object({ choice: z.literal("join"), behind: id, reason }).strict(),
  z.object({ choice: z.literal("queue"), behind: id, reason }).strict(),
]);
export type Assignment = z.infer<typeof assignmentSchema>;
export const waitsForSchema = id;

const decisionSchema = z.object({ continues: id, decided_by: z.enum(["ceo", "owner"]), reason, decided_at_ms: time }).strict();
export type OverlapDecision = z.infer<typeof decisionSchema>;

const overlapQuestSchema = z.object({ task_id: id, whole_file: z.boolean(), lines }).strict();
export type OverlapQuest = z.infer<typeof overlapQuestSchema>;

const overlapSchema = z
  .object({
    id,
    project_id: id,
    path,
    quests: z.tuple([overlapQuestSchema, overlapQuestSchema]),
    margin_lines: z.number().int().min(0).max(MAX_MARGIN_LINES),
    detected_at_ms: time,
    decision: decisionSchema.nullable(),
  })
  .strict()
  .refine(({ quests: [first, second], decision }) => first.task_id !== second.task_id && (decision === null || [first.task_id, second.task_id].includes(decision.continues)));
export type OverlapRecord = z.infer<typeof overlapSchema>;

const changedFileSchema = z.object({ path, whole_file: z.boolean(), lines }).strict();
export type ChangedFile = z.infer<typeof changedFileSchema>;

const reportedSchema = z.object({ path, chat_id: id, reported_at_ms: time }).strict();
export type ReportedEdit = z.infer<typeof reportedSchema>;

const isUnique = (keys: readonly string[]) => new Set(keys).size === keys.length;

const editsSchema = z
  .object({
    task_id: id,
    observed_at_ms: time.nullable(),
    observed_by_chat_id: id.nullable(),
    is_incomplete: z.boolean(),
    incomplete_reason: reason.nullish(),
    files: boundedArray(changedFileSchema, MAX_FILES),
    reported: boundedArray(reportedSchema, MAX_REPORTED),
    overlaps: boundedArray(overlapSchema, MAX_OVERLAPS),
  })
  .strict()
  .refine(({ files, overlaps }) => isUnique(files.map((file) => file.path)) && isUnique(overlaps.map((overlap) => overlap.id)));

export type QuestEdits = Omit<z.infer<typeof editsSchema>, "incomplete_reason"> & { incomplete_reason: string | null };

export function readEdits(value: unknown, taskId: string): QuestEdits {
  const edits = editsSchema.safeParse(value);
  const isThisQuest = edits.success && edits.data.task_id === taskId && edits.data.overlaps.every((overlap) => overlap.quests.some((quest) => quest.task_id === taskId));
  if (!edits.success || !isThisQuest) throw new Error("The controller returned changes this screen does not understand.");
  return { ...edits.data, incomplete_reason: edits.data.incomplete_reason ?? null };
}

export function readDecidedOverlap(value: unknown, overlapId: string, continues: string): OverlapRecord {
  const reply = z.object({ overlap: overlapSchema }).strict().safeParse(value);
  if (!reply.success) throw new Error("The controller returned a decision this screen does not understand.");
  const { overlap } = reply.data;
  if (overlap.id !== overlapId || overlap.decision?.continues !== continues) throw new Error("The controller returned another decision than the one sent.");
  return overlap;
}

export function createOverlapClient(token: string) {
  const request = createRequester(token);
  return {
    edits: async (taskId: string, signal?: AbortSignal) => readEdits(await request(`/tasks/${encodeURIComponent(taskId)}/edits`, undefined, signal), taskId),
    decide: async (overlapId: string, continues: string, reason: string) =>
      readDecidedOverlap(await request(`/portfolio/overlaps/${encodeURIComponent(overlapId)}/decide`, { continues, reason }), overlapId, continues),
  };
}
export type OverlapClient = ReturnType<typeof createOverlapClient>;
