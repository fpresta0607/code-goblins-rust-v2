import { z } from "zod";
import { ApiError } from "./client.ts";
import { loadableFromError } from "./ui/loadable.ts";
import { visualParts, type Widget } from "./visual-schema.ts";

export const MAX_PLAN_NOTES = 16;
export const NOTE_MAX_BYTES = 2048;
export const QUOTE_MAX_BYTES = 512;
export const STAGES_COMPONENT = "stages";
const POINT_STEP = 0.05;
const POINT_PRECISION = 1000;

export const isTooLong = (text: string, maxBytes: number) => new TextEncoder().encode(text).length > maxBytes;

const componentId = z.string().regex(/^[A-Za-z0-9_.:-]{1,160}$/);
const partId = z.string().regex(/^[A-Za-z0-9_.-]{1,128}$/);
const offset = z.number().int().nonnegative();
const fraction = z.number().min(0).max(1);

const phraseSchema = z.object({ kind: z.literal("phrase"), component_id: componentId, start: offset, end: offset, quote: z.string() }).strict();
const anchorSchema = z
  .discriminatedUnion("kind", [
    phraseSchema,
    z.object({ kind: z.literal("part"), component_id: componentId, part_id: partId }).strict(),
    z.object({ kind: z.literal("point"), component_id: componentId, x: fraction, y: fraction }).strict(),
  ])
  .refine(
    (anchor) =>
      anchor.kind !== "phrase" ||
      (anchor.start < anchor.end && anchor.end - anchor.start === anchor.quote.length && anchor.quote.trim() !== "" && !isTooLong(anchor.quote, QUOTE_MAX_BYTES)),
  );

export type NoteAnchor = z.infer<typeof anchorSchema>;
export type PhraseAnchor = z.infer<typeof phraseSchema>;
export type Point = { x: number; y: number };

export const reviseInputSchema = z
  .object({
    operation_id: z.string().min(1),
    revision: z.number().int().positive(),
    notes: z
      .array(
        z
          .object({
            anchor: anchorSchema,
            text: z.string().refine((text) => text.trim() !== "" && !isTooLong(text, NOTE_MAX_BYTES)),
          })
          .strict(),
      )
      .min(1)
      .max(MAX_PLAN_NOTES),
  })
  .strict();
export type ReviseInput = z.infer<typeof reviseInputSchema>;

export const reviseReplySchema = z.object({ proposal: z.object({ id: z.string(), state: z.literal("revising"), revision: z.number().int().positive() }) });

export type PlanNote = { id: number; anchor: NoteAnchor; target: string; text: string };

export type PlanReviewDraft = {
  revision: number | undefined;
  notes: readonly PlanNote[];
  pending: { anchor: NoteAnchor; target: string } | null;
  draft: string;
  refusal: NotesRefusal | null;
};

export type PlanComponent =
  | { kind: "text"; id: string; text: string }
  | { kind: "picture"; id: string; picture: Extract<Widget, { kind: "image" }> }
  | { kind: "widget"; id: string; widget: Widget };

export function planComponents(nodeId: string, instruction: string): PlanComponent[] {
  return visualParts(instruction, false).flatMap((part, index): PlanComponent[] => {
    const id = `${nodeId}:${index}`;
    if (part.kind === "widget") return [part.widget.kind === "image" ? { kind: "picture", id, picture: part.widget } : { kind: "widget", id, widget: part.widget }];
    const text = part.kind === "markdown" ? part.text : part.kind === "pending" ? "" : part.raw;
    return text.trim() ? [{ kind: "text", id, text }] : [];
  });
}

export function phraseAnchor(componentId: string, text: string, selectionStart: number, selectionEnd: number): PhraseAnchor | null {
  const selected = text.slice(selectionStart, selectionEnd);
  const quote = selected.trim();
  if (!quote) return null;
  const start = selectionStart + selected.length - selected.trimStart().length;
  return { kind: "phrase", component_id: componentId, start, end: start + quote.length, quote };
}

const toFraction = (value: number) => Math.round(Math.min(1, Math.max(0, value)) * POINT_PRECISION) / POINT_PRECISION;

export function pointAt(componentId: string, x: number, y: number): Extract<NoteAnchor, { kind: "point" }> {
  return { kind: "point", component_id: componentId, x: toFraction(x), y: toFraction(y) };
}

const ARROW_STEPS: Readonly<Record<string, Point>> = {
  ArrowLeft: { x: -POINT_STEP, y: 0 },
  ArrowRight: { x: POINT_STEP, y: 0 },
  ArrowUp: { x: 0, y: -POINT_STEP },
  ArrowDown: { x: 0, y: POINT_STEP },
};

export function movedPoint(point: Point | null, key: string): Point | null {
  const step = Object.hasOwn(ARROW_STEPS, key) ? ARROW_STEPS[key] : null;
  if (!step) return null;
  if (!point) return { x: 0.5, y: 0.5 };
  return { x: toFraction(point.x + step.x), y: toFraction(point.y + step.y) };
}

const third = (value: number) => (value < 1 / 3 ? 0 : value < 2 / 3 ? 1 : 2);
const ROWS = ["top", "", "bottom"];
const COLUMNS = ["left", "", "right"];

export function pointWords(x: number, y: number): string {
  return [ROWS[third(y)], COLUMNS[third(x)]].filter(Boolean).join(" ") || "middle";
}

export function reviseInput(operationId: string, revision: number, notes: readonly PlanNote[]): ReviseInput {
  return { operation_id: operationId, revision, notes: notes.map(({ anchor, text }) => ({ anchor, text })) };
}

export type NotesRefusal = "unserved" | "changed";

export function primaryAction(isServed: boolean, noteCount: number): "send" | "approve" {
  return isServed && noteCount > 0 ? "send" : "approve";
}

export const NOTES_BOUNDARY_LINES: Readonly<Record<NotesRefusal, string>> = {
  unserved: "Notes are not reported yet",
  changed: "This plan changed after you opened it",
};

export function notesRefusal(error: unknown): NotesRefusal | null {
  if (!(error instanceof ApiError)) return null;
  if (loadableFromError(error).status === "unavailable") return "unserved";
  return error.status === 409 ? "changed" : null;
}

export function notesBoundary(shownRevision: number | undefined, reportedRevision: number | undefined, refusal: NotesRefusal | null): NotesRefusal | null {
  if (shownRevision === undefined || refusal === "unserved") return "unserved";
  if (refusal === "changed" || reportedRevision !== shownRevision) return "changed";
  return null;
}
