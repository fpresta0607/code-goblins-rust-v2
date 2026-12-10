import { z } from "zod";
import { createRequester } from "./client.ts";

export const MAX_TITLE_BYTES = 120;
export const MAX_ASK_BYTES = 8 * 1024;
export const MIN_INTERVAL_SECONDS = 60;
export const MAX_INTERVAL_SECONDS = 31_536_000;

const id = z.string().min(1);
const timestamp = z.number().int().nonnegative();

const timingSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("once"), at_ms: timestamp }),
  z.object({ kind: z.literal("every"), first_at_ms: timestamp, interval_seconds: z.number().int().min(MIN_INTERVAL_SECONDS).max(MAX_INTERVAL_SECONDS) }),
]);
export type Timing = z.infer<typeof timingSchema>;

const runSchema = z
  .object({
    due_at_ms: timestamp,
    state: z.enum(["waiting", "in_progress", "handed", "failed", "cancelled", "uncertain", "withdrawn"]),
    missed_due_at_ms: z.array(timestamp),
    missed_count: z.number().int().nonnegative(),
    started_at_ms: timestamp,
    settled_at_ms: timestamp.nullable(),
  })
  .refine((run) => run.missed_due_at_ms.length <= run.missed_count);
export type ScheduleRun = z.infer<typeof runSchema>;

const scheduleSchema = z.object({
  id,
  project_id: id,
  title: z.string().min(1),
  ask: z.string().min(1),
  timing: timingSchema,
  revision: z.number().int().positive(),
  is_paused: z.boolean(),
  next_due_at_ms: timestamp.nullable(),
  last_run: runSchema.nullable(),
  created_at_ms: timestamp,
  updated_at_ms: timestamp,
});
export type Schedule = z.infer<typeof scheduleSchema>;
export type ScheduleEntry = Pick<Schedule, "project_id" | "title" | "ask" | "timing">;

const listSchema = z.object({
  schedules: z.array(scheduleSchema).refine((schedules) => new Set(schedules.map((schedule) => schedule.id)).size === schedules.length),
});
const savedSchema = z.object({ schedule: scheduleSchema });
const deletedSchema = z.object({ deleted: z.object({ id, is_run_in_progress: z.boolean() }) });

const NOT_UNDERSTOOD = "The controller returned a schedule reply this screen does not understand.";

function parse<Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, value: unknown): Output {
  const result = schema.safeParse(value);
  if (!result.success) throw new Error(NOT_UNDERSTOOD);
  return result.data;
}

export function createSchedulesClient(token: string) {
  const request = createRequester(token);
  const saved = async (scheduleId: string, path: string, body: unknown) => {
    const { schedule } = parse(savedSchema, await request(path, body));
    if (schedule.id !== scheduleId) throw new Error(NOT_UNDERSTOOD);
    return schedule;
  };
  const addressOf = (scheduleId: string, action: string) => `/schedules/${encodeURIComponent(scheduleId)}/${action}`;
  return {
    schedules: async (signal?: AbortSignal) => parse(listSchema, await request("/schedules", undefined, signal)).schedules,
    create: (scheduleId: string, entry: ScheduleEntry) => saved(scheduleId, "/schedules", { id: scheduleId, ...entry }),
    edit: (scheduleId: string, expectedRevision: number, entry: ScheduleEntry) => saved(scheduleId, addressOf(scheduleId, "edit"), { expected_revision: expectedRevision, ...entry }),
    pause: (scheduleId: string) => saved(scheduleId, addressOf(scheduleId, "pause"), {}),
    resume: (scheduleId: string) => saved(scheduleId, addressOf(scheduleId, "resume"), {}),
    remove: async (scheduleId: string) => {
      const { deleted } = parse(deletedSchema, await request(addressOf(scheduleId, "delete"), {}));
      if (deleted.id !== scheduleId) throw new Error(NOT_UNDERSTOOD);
      return deleted;
    },
  };
}
