import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { ApiError, createRequester } from "./client.ts";
import { isPictureSize, readPicture, type Picture } from "./project-api.ts";
import { parseWidget, type Widget } from "./visual-schema.ts";

const MAX_LINE = 180;
const MAX_CEO_LINE = 240;
const MAX_NAME = 48;
const MAX_PICTURES = 2;
const MAX_EXPLAIN_TITLE = 80;
const MAX_EXPLAIN_BODY = 600;
const MAX_STEPS = 24;

const oneLine = (max: number) =>
  z
    .string()
    .min(1)
    .max(max)
    .refine((text) => !/[\u0000-\u001f\u007f]/.test(text));

const sha256 = z.string().regex(/^[a-f0-9]{64}$/);
const pictureSchema = z
  .object({ sha256, width: z.number(), height: z.number() })
  .refine((picture) => isPictureSize(picture.width, picture.height));
export type ShowPicture = z.infer<typeof pictureSchema>;

const widgetSchema = z.unknown().transform((value, context): Widget | null => {
  if (value === null) return null;
  try {
    return parseWidget(JSON.stringify(value));
  } catch {
    context.addIssue({ code: z.ZodIssueCode.custom, message: "unreadable widget" });
    return z.NEVER;
  }
});

const changeSchema = z
  .object({ path: z.string(), added: z.number().int().nonnegative(), removed: z.number().int().nonnegative(), lines: boundedArray(z.unknown(), 96) })
  .transform((change, context) => {
    try {
      const diff = parseWidget(JSON.stringify({ version: 1, kind: "diff", title: "Change", path: change.path, lines: change.lines }));
      if (diff.kind !== "diff") throw new Error("not a diff");
      return { path: diff.path, added: change.added, removed: change.removed, lines: diff.lines };
    } catch {
      context.addIssue({ code: z.ZodIssueCode.custom, message: "unreadable change" });
      return z.NEVER;
    }
  });
export type ShowChange = z.infer<typeof changeSchema>;

const explainSchema = z.object({
  title: oneLine(MAX_EXPLAIN_TITLE),
  body: z
    .string()
    .min(1)
    .max(MAX_EXPLAIN_BODY)
    .refine((body) => !/[\u0000-\u0009\u000b-\u001f\u007f]/.test(body)),
});

const steps = z.number().int().min(0).max(MAX_STEPS);
const progressSchema = z
  .object({ steps_done: steps.nullable(), steps_total: steps.min(1).nullable(), happened: oneLine(MAX_LINE), next: oneLine(MAX_LINE).nullable() })
  .refine(({ steps_done, steps_total }) => (steps_done === null) === (steps_total === null) && (steps_done === null || steps_total === null || steps_done <= steps_total));

const recordSchema = z.object({
  seq: z.number().int().positive(),
  chat_id: z.string().min(1),
  quest_id: z.string().min(1).nullable(),
  stage: oneLine(MAX_NAME).nullable(),
  goblin: oneLine(MAX_NAME),
  origin: z.enum(["goblin", "picture", "plan", "progress"]),
  kind: z.enum(["picture", "pair", "diagram", "chart", "change", "route", "explain", "progress"]),
  line: oneLine(MAX_CEO_LINE),
  caption: oneLine(MAX_LINE).nullable(),
  pictures: boundedArray(pictureSchema, MAX_PICTURES),
  widget: widgetSchema,
  change: changeSchema.nullable(),
  explain: explainSchema.nullish().transform((explain) => explain ?? null),
  progress: progressSchema.nullish().transform((progress) => progress ?? null),
  in_chat: z.boolean(),
  created_at_ms: z.number().int().nonnegative(),
});
type ShowRecord = z.infer<typeof recordSchema>;

export type ShowFigure = { kind: "picture"; picture: ShowPicture } | { kind: "widget"; widget: Widget };

export type ShowPiece =
  | { kind: "picture"; picture: ShowPicture }
  | { kind: "pair"; before: ShowPicture; after: ShowPicture }
  | { kind: "widget"; widget: Widget }
  | { kind: "change"; change: ShowChange }
  | { kind: "route" }
  | { kind: "explain"; title: string; body: string; figure: ShowFigure | null }
  | { kind: "progress"; stepsDone: number | null; stepsTotal: number | null; happened: string; next: string | null };

export type ShowKind = ShowRecord["kind"];

export type Show = Omit<ShowRecord, "pictures" | "widget" | "change" | "explain" | "progress"> & { piece: ShowPiece };

export type ShowsPage = { shows: Show[]; lastSeq: number; isQuiet: boolean };

const CHART_KINDS: readonly Widget["kind"][] = ["bar", "line", "metrics"];

function pieceOf({ kind, origin, caption, pictures, widget, change, explain, progress }: ShowRecord): ShowPiece | null {
  const [first, second] = pictures;
  const hasOnly = (count: number, hasWidget: boolean, hasChange: boolean) =>
    pictures.length === count && (widget !== null) === hasWidget && (change !== null) === hasChange && (explain === null) === (kind !== "explain") && (progress === null) === (kind !== "progress");
  if (caption === null && origin !== "progress") return null;
  switch (kind) {
    case "picture":
      return hasOnly(1, false, false) ? { kind: "picture", picture: first } : null;
    case "pair":
      return hasOnly(2, false, false) ? { kind: "pair", before: first, after: second } : null;
    case "diagram":
      if (hasOnly(1, false, false)) return { kind: "picture", picture: first };
      return hasOnly(0, true, false) && widget?.kind === "diagram" ? { kind: "widget", widget } : null;
    case "chart":
      return hasOnly(0, true, false) && widget !== null && CHART_KINDS.includes(widget.kind) ? { kind: "widget", widget } : null;
    case "change":
      return hasOnly(0, false, true) && change !== null ? { kind: "change", change } : null;
    case "route":
      return hasOnly(0, false, false) ? { kind: "route" } : null;
    case "explain":
      if (explain === null) return null;
      if (hasOnly(0, false, false)) return { kind: "explain", ...explain, figure: null };
      if (hasOnly(1, false, false)) return { kind: "explain", ...explain, figure: { kind: "picture", picture: first } };
      return hasOnly(0, true, false) && widget?.kind === "diagram" ? { kind: "explain", ...explain, figure: { kind: "widget", widget } } : null;
    case "progress":
      return hasOnly(0, false, false) && progress !== null
        ? { kind: "progress", stepsDone: progress.steps_done, stepsTotal: progress.steps_total, happened: progress.happened, next: progress.next }
        : null;
  }
}

export function readShow(value: unknown): Show | null {
  const parsed = recordSchema.safeParse(value);
  if (!parsed.success) return null;
  const piece = pieceOf(parsed.data);
  if (!piece) return null;
  const { seq, chat_id, quest_id, stage, goblin, origin, kind, line, caption, in_chat, created_at_ms } = parsed.data;
  return { seq, chat_id, quest_id, stage, goblin, origin, kind, line, caption, in_chat, created_at_ms, piece };
}

const pageSchema = z.object({ shows: boundedArray(z.unknown(), 200), quiet: z.boolean() });
const seqSchema = z.object({ seq: z.number().int().positive() });

export function readShowsPage(value: unknown, afterSeq: number): ShowsPage {
  const page = pageSchema.safeParse(value);
  if (!page.success) throw new Error("The controller returned shows this screen does not understand.");
  const seqs = page.data.shows.flatMap((entry) => {
    const parsed = seqSchema.safeParse(entry);
    return parsed.success ? [parsed.data.seq] : [];
  });
  return {
    shows: page.data.shows.flatMap((entry) => readShow(entry) ?? []),
    lastSeq: Math.max(afterSeq, ...seqs),
    isQuiet: page.data.quiet,
  };
}

export function createShowsClient(token: string) {
  const request = createRequester(token);
  return {
    shows: async (afterSeq: number, signal?: AbortSignal) => readShowsPage(await request(`/shows?after_seq=${afterSeq}`, undefined, signal), afterSeq),
    picture: async (digest: string, signal?: AbortSignal): Promise<Picture> => {
      const picture = await readPicture(token, `/shows/pictures/${encodeURIComponent(digest)}`, signal);
      if (picture.sha256 !== digest) throw new Error("The controller returned another picture than the one asked for.");
      return picture;
    },
    setQuiet: async (quiet: boolean) => {
      if (!token) throw new Error("Open Home from the running Goblins controller.");
      const response = await fetch("/v2/shows/quiet", {
        method: "PUT",
        redirect: "error",
        cache: "no-store",
        headers: { "X-Goblins-Token": token, "Content-Type": "application/json" },
        body: JSON.stringify({ quiet }),
      });
      const value: unknown = await response.json().catch(() => null);
      const refusal = z.object({ error: z.string().min(1) }).safeParse(value);
      if (!response.ok) throw new ApiError(refusal.success ? refusal.data.error : `Request failed (${response.status}).`, response.status);
      const kept = z.object({ quiet: z.boolean() }).safeParse(value);
      if (!kept.success) throw new Error("The controller returned a switch this screen does not understand.");
      return kept.data.quiet;
    },
  };
}
export type ShowsClient = ReturnType<typeof createShowsClient>;
