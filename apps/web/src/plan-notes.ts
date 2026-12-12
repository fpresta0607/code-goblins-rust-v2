import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { ApiError } from "./client.ts";
import { loadableFromError } from "./ui/loadable.ts";
import { visualParts, type ProducedPart, type Widget } from "./visual-schema.ts";

export const MAX_PLAN_NOTES = 16;
export const MAX_PLAN_QUESTIONS = 8;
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
    z.object({ kind: z.literal("question"), question_id: partId, option_id: partId }).strict(),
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
    notes: boundedArray(
      z
        .object({
          anchor: anchorSchema,
          text: z.string().refine((text) => text.trim() !== "" && !isTooLong(text, NOTE_MAX_BYTES)),
        })
        .strict(),
      MAX_PLAN_NOTES + MAX_PLAN_QUESTIONS,
      1,
    ).refine((notes) => {
      const answered = notes.flatMap(({ anchor }) => (anchor.kind === "question" ? [anchor.question_id] : []));
      return notes.length - answered.length <= MAX_PLAN_NOTES && answered.length <= MAX_PLAN_QUESTIONS && new Set(answered).size === answered.length;
    }),
  })
  .strict();
export type ReviseInput = z.infer<typeof reviseInputSchema>;

export const reviseReplySchema = z.object({ proposal: z.object({ id: z.string(), state: z.literal("revising"), revision: z.number().int().positive() }) });

export type PlanNote = { id: number; anchor: NoteAnchor; target: string; text: string };

const questionSchema = z
  .object({
    id: partId,
    question: z.string().trim().min(1).max(300),
    options: boundedArray(z.object({ id: partId, label: z.string().trim().min(1).max(120) }).strict(), 8, 2).refine((options) => new Set(options.map((option) => option.id)).size === options.length),
    recommended: partId.optional(),
    node_id: partId,
  })
  .strict()
  .refine((question) => question.recommended === undefined || question.options.some((option) => option.id === question.recommended));
const questionsSchema = boundedArray(questionSchema, MAX_PLAN_QUESTIONS).refine((questions) => new Set(questions.map((question) => question.id)).size === questions.length);

export type PlanQuestion = z.infer<typeof questionSchema>;

export function planQuestions(questions: unknown, nodeIds: readonly string[]): PlanQuestion[] {
  if (questions === undefined) return [];
  const parsed = questionsSchema.safeParse(questions);
  if (!parsed.success || parsed.data.some((question) => !nodeIds.includes(question.node_id))) {
    throw new Error("The controller returned plan questions this build does not understand");
  }
  return parsed.data;
}

export type QuestionOption = PlanQuestion["options"][number];

export function withAnswer(notes: readonly PlanNote[], question: PlanQuestion, option: QuestionOption): PlanNote[] {
  const answer = { anchor: { kind: "question", question_id: question.id, option_id: option.id }, target: question.question, text: option.label } as const;
  const previous = notes.find((note) => note.anchor.kind === "question" && note.anchor.question_id === question.id);
  if (previous) return notes.map((note) => (note === previous ? { ...note, ...answer } : note));
  return [...notes, { id: (notes.at(-1)?.id ?? 0) + 1, ...answer }];
}

export type PlanMark = { number: number; anchor: NoteAnchor; isWriting: boolean; isFocused: boolean };

export function planMarks(notes: readonly PlanNote[], writing: NoteAnchor | null, focusedId: number | null): PlanMark[] {
  const saved = notes.map((note, index) => ({ number: index + 1, anchor: note.anchor, isWriting: false, isFocused: note.id === focusedId }));
  return writing ? [...saved, { number: notes.length + 1, anchor: writing, isWriting: true, isFocused: false }] : saved;
}

export const MARK_SPACER = "   ";

export type TextRange = { number: number; start: number; end: number; isWriting: boolean; isFocused: boolean };
export type MarkedPiece = { kind: "text"; start: number; text: string; depth: number } | { kind: "number"; at: number; range: TextRange };

export function markedPieces(text: string, ranges: readonly TextRange[]): MarkedPiece[] {
  const clamp = (offset: number) => Math.min(Math.max(offset, 0), text.length);
  const kept = ranges.map((range) => ({ ...range, start: clamp(range.start), end: clamp(range.end) })).filter((range) => range.start < range.end);
  const edges = [...new Set([0, text.length, ...kept.flatMap((range) => [range.start, range.end])])].sort((first, second) => first - second);
  const pieces: MarkedPiece[] = [];
  for (const [index, start] of edges.entries()) {
    const ending = kept.filter((range) => range.end === start).sort((first, second) => first.number - second.number);
    pieces.push(...ending.map((range) => ({ kind: "number", at: start, range }) as const));
    const end = edges.at(index + 1);
    if (end === undefined) break;
    pieces.push({ kind: "text", start, text: text.slice(start, end), depth: kept.filter((range) => range.start <= start && range.end >= end).length });
  }
  return pieces;
}

export function shownText(piece: MarkedPiece): string {
  if (piece.kind === "text") return piece.text;
  return piece.range.isWriting ? "" : MARK_SPACER;
}

export function sourceOffset(pieces: readonly MarkedPiece[], shownOffset: number): number {
  let passed = 0;
  for (const piece of pieces) {
    const length = shownText(piece).length;
    if (shownOffset <= passed + length) return piece.kind === "text" ? piece.start + Math.max(0, shownOffset - passed) : piece.at;
    passed += length;
  }
  const last = pieces.at(-1);
  if (!last) return 0;
  return last.kind === "text" ? last.start + last.text.length : last.at;
}

export function isAnsweredOnly(questions: readonly PlanQuestion[], notes: readonly PlanNote[]): boolean {
  const answered = new Set(notes.flatMap(({ anchor }) => (anchor.kind === "question" ? [anchor.question_id] : [])));
  return questions.length > 0 && answered.size === notes.length && questions.every((question) => answered.has(question.id));
}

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
  | { kind: "artifact"; id: string; part: Exclude<ProducedPart, { kind: "invalid" }> };

export function planComponents(nodeId: string, instruction: string): PlanComponent[] {
  return visualParts(instruction, false).flatMap((part, index): PlanComponent[] => {
    const id = `${nodeId}:${index}`;
    if (part.kind === "widget") return [part.widget.kind === "image" ? { kind: "picture", id, picture: part.widget } : { kind: "artifact", id, part: { kind: "widget", widget: part.widget } }];
    if (part.kind === "a2ui") return [{ kind: "artifact", id, part: { kind: "a2ui", raw: part.raw } }];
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
