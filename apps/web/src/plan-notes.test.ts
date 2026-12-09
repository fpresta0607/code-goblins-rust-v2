import test from "node:test";
import assert from "node:assert/strict";
import { ApiError } from "./client.ts";
import {
  MAX_PLAN_NOTES,
  NOTE_MAX_BYTES,
  QUOTE_MAX_BYTES,
  movedPoint,
  notesBoundary,
  notesRefusal,
  phraseAnchor,
  planComponents,
  pointAt,
  isAnsweredOnly,
  markedPieces,
  MARK_SPACER,
  planMarks,
  shownText,
  sourceOffset,
  type TextRange,
  planQuestions,
  pointWords,
  primaryAction,
  withAnswer,
  reviseInput,
  reviseInputSchema,
  reviseReplySchema,
  type NoteAnchor,
  type PlanNote,
  type PlanQuestion,
} from "./plan-notes.ts";

const TEXT = "Retry a failed charge twice, then hand the order to support.";
const PHRASE: NoteAnchor = { kind: "phrase", component_id: "charge:0", start: 22, end: 27, quote: "twice" };
const PART: NoteAnchor = { kind: "part", component_id: "stages", part_id: "charge" };
const POINT: NoteAnchor = { kind: "point", component_id: "banner:1", x: 0.25, y: 0.75 };
const note = (id: number, anchor: NoteAnchor, text: string): PlanNote => ({ id, anchor, target: "shown words", text });

test("a selection becomes a phrase that quotes exactly the words it covers", () => {
  assert.deepEqual(phraseAnchor("charge:0", TEXT, 22, 27), PHRASE);
  assert.equal(TEXT.slice(PHRASE.start, PHRASE.end), "twice");
});

test("a selection drops the spaces at its edges", () => {
  assert.deepEqual(phraseAnchor("charge:0", TEXT, 21, 29), { ...PHRASE, end: 28, quote: "twice," });
});

for (const [name, start, end] of [
  ["an empty selection", 5, 5],
  ["a selection of spaces", 21, 22],
] as const) {
  test(`${name} is no phrase`, () => {
    assert.equal(phraseAnchor("charge:0", TEXT, start, end), null);
  });
}

test("a phrase counts offsets in the code units the text is sent in", () => {
  const text = "Ship 🚀 then retry";
  const anchor = phraseAnchor("charge:0", text, 8, 18);
  assert.deepEqual(anchor, { kind: "phrase", component_id: "charge:0", start: 8, end: 18, quote: "then retry" });
  assert.ok(reviseInputSchema.safeParse({ operation_id: "op", revision: 1, notes: [{ anchor, text: "Why?" }] }).success);
});

test("a point is placed in fractions of the picture, kept inside it", () => {
  assert.deepEqual(pointAt("banner:1", 0.25, 0.75), POINT);
  assert.deepEqual(pointAt("banner:1", -0.2, 1.4), { kind: "point", component_id: "banner:1", x: 0, y: 1 });
  assert.deepEqual(pointAt("banner:1", 0.33333, 0.66666), { kind: "point", component_id: "banner:1", x: 0.333, y: 0.667 });
});

const MOVES: readonly (readonly [string, { x: number; y: number } | null, { x: number; y: number } | null])[] = [
  ["ArrowRight", { x: 0.5, y: 0.5 }, { x: 0.55, y: 0.5 }],
  ["ArrowLeft", { x: 0.5, y: 0.5 }, { x: 0.45, y: 0.5 }],
  ["ArrowUp", { x: 0.5, y: 0.5 }, { x: 0.5, y: 0.45 }],
  ["ArrowDown", { x: 0.5, y: 0.5 }, { x: 0.5, y: 0.55 }],
  ["ArrowRight", { x: 0.98, y: 0.1 }, { x: 1, y: 0.1 }],
  ["ArrowUp", { x: 0.2, y: 0.02 }, { x: 0.2, y: 0 }],
  ["ArrowDown", null, { x: 0.5, y: 0.5 }],
  ["Enter", { x: 0.5, y: 0.5 }, null],
];

for (const [key, from, expected] of MOVES) {
  test(`${key} moves a point from ${JSON.stringify(from)} to ${JSON.stringify(expected)}`, () => {
    assert.deepEqual(movedPoint(from, key), expected);
  });
}

const WORDS: readonly (readonly [number, number, string])[] = [
  [0.1, 0.1, "top left"],
  [0.5, 0.1, "top"],
  [0.9, 0.1, "top right"],
  [0.1, 0.5, "left"],
  [0.5, 0.5, "middle"],
  [0.9, 0.5, "right"],
  [0.1, 0.9, "bottom left"],
  [0.5, 0.9, "bottom"],
  [1, 1, "bottom right"],
];

for (const [x, y, words] of WORDS) {
  test(`a point at ${x}, ${y} reads as ${words}`, () => {
    assert.equal(pointWords(x, y), words);
  });
}

test("a stage's instruction is split into its text and its pictures, each with an ID inside the plan", () => {
  const picture = { version: 1, kind: "image", title: "Receipt", path: "docs/receipt.png", sha256: "a".repeat(64) };
  const instruction = `Show the banner here.\n\n\`\`\`goblin-ui\n${JSON.stringify(picture)}\n\`\`\`\nAbove the totals.`;
  assert.deepEqual(planComponents("banner", instruction), [
    { kind: "text", id: "banner:0", text: "Show the banner here.\n" },
    { kind: "picture", id: "banner:1", picture: { ...picture, kind: "image" } },
    { kind: "text", id: "banner:2", text: "Above the totals." },
  ]);
});

test("blank text is left out and other widgets are shown as they were sent", () => {
  const chart = { version: 1, kind: "bar", title: "Retries", unit: "orders", items: [{ label: "Monday", value: 3 }] };
  assert.deepEqual(planComponents("charge", `\`\`\`goblin-ui\n${JSON.stringify(chart)}\n\`\`\`\n   `), [{ kind: "artifact", id: "charge:0", part: { kind: "widget", widget: { ...chart, kind: "bar" } } }]);
});

test("a component in a stage is drawn through the catalog, not shown as its words", () => {
  const surface = '{"version":"v0.9.1","createSurface":{"surfaceId":"s","catalogId":"https://a2ui.org/specification/v0_9_1/catalogs/basic/catalog.json"}}';
  assert.deepEqual(planComponents("charge", `\`\`\`a2ui\n${surface}\n\`\`\``), [{ kind: "artifact", id: "charge:0", part: { kind: "a2ui", raw: surface } }]);
});

test("a fence the renderer cannot draw keeps its words as text", () => {
  assert.deepEqual(planComponents("charge", "```goblin-ui\nnot a widget\n```"), [{ kind: "text", id: "charge:0", text: "not a widget" }]);
});

test("the submission carries the operation, the revision shown and each note's anchor and words in order", () => {
  const notes = [note(1, PHRASE, "Two is enough."), note(2, PART, "Run this one last."), note(3, POINT, "Put it here.")];
  const input = reviseInput("op-1", 3, notes);
  assert.deepEqual(input, {
    operation_id: "op-1",
    revision: 3,
    notes: [
      { anchor: PHRASE, text: "Two is enough." },
      { anchor: PART, text: "Run this one last." },
      { anchor: POINT, text: "Put it here." },
    ],
  });
  assert.deepEqual(reviseInputSchema.parse(input), input);
});

const at = (anchor: unknown, text = "A note") => ({ operation_id: "op", revision: 1, notes: [{ anchor, text }] });
const REFUSED: readonly (readonly [string, unknown])[] = [
  ["no notes", { operation_id: "op", revision: 1, notes: [] }],
  [`${MAX_PLAN_NOTES + 1} notes`, { operation_id: "op", revision: 1, notes: Array.from({ length: MAX_PLAN_NOTES + 1 }, () => ({ anchor: PART, text: "A note" })) }],
  ["a revision of zero", { ...at(PART), revision: 0 }],
  ["a fractional revision", { ...at(PART), revision: 1.5 }],
  ["no operation", { ...at(PART), operation_id: "" }],
  ["a blank note", at(PART, "   ")],
  ["a note over its byte limit", at(PART, "é".repeat(NOTE_MAX_BYTES / 2 + 1))],
  ["a point left of the picture", at({ ...POINT, x: -0.01 })],
  ["a point below the picture", at({ ...POINT, y: 1.01 })],
  ["a point that is not a number", at({ ...POINT, x: Number.NaN })],
  ["a phrase that ends before it starts", at({ ...PHRASE, start: 27, end: 22 })],
  ["an empty phrase", at({ ...PHRASE, end: 22, quote: "" })],
  ["a negative start", at({ ...PHRASE, start: -1, end: 4 })],
  ["a quote longer than its range", at({ ...PHRASE, quote: "twice, then" })],
  ["a quote over its byte limit", at({ ...PHRASE, start: 0, end: QUOTE_MAX_BYTES + 1, quote: "a".repeat(QUOTE_MAX_BYTES + 1) })],
  ["a component outside the plan's ID shape", at({ ...PART, component_id: "../secrets" })],
  ["a part with a separator in its ID", at({ ...PART, part_id: "charge:0" })],
  ["an unknown kind", at({ kind: "region", component_id: "stages" })],
  ["an anchor with a label", at({ ...PART, label: "Build" })],
  ["an extra field", { ...at(PART), approved: true }],
];

for (const [name, body] of REFUSED) {
  test(`the submission refuses ${name}`, () => {
    assert.equal(reviseInputSchema.safeParse(body).success, false);
  });
}

test("the submission takes exactly the most notes and the longest quote it allows", () => {
  const notes = Array.from({ length: MAX_PLAN_NOTES }, () => ({ anchor: { ...PHRASE, start: 0, end: QUOTE_MAX_BYTES, quote: "a".repeat(QUOTE_MAX_BYTES) }, text: "é".repeat(NOTE_MAX_BYTES / 2) }));
  assert.ok(reviseInputSchema.safeParse({ operation_id: "op", revision: 1, notes }).success);
});

test("the reply names the proposal, its revision and that it waits on a new plan", () => {
  assert.ok(reviseReplySchema.safeParse({ proposal: { id: "retry", state: "revising", revision: 2 } }).success);
  assert.equal(reviseReplySchema.safeParse({ proposal: { id: "retry", state: "approved", revision: 2 } }).success, false);
});

const BOUNDARIES: readonly (readonly [string, number | undefined, number | undefined, "unserved" | "changed" | null, "unserved" | "changed" | null])[] = [
  ["notes open on the revision shown", 2, 2, null, null],
  ["an engine that reports no revision serves no notes", undefined, undefined, null, "unserved"],
  ["an engine that refused the route serves no notes", 2, 2, "unserved", "unserved"],
  ["a newer revision reported since the card opened", 2, 3, null, "changed"],
  ["an engine that refused a revision it no longer has", 2, 2, "changed", "changed"],
  ["a proposal whose revision is no longer reported", 2, undefined, null, "changed"],
];

for (const [name, shown, reported, refusal, expected] of BOUNDARIES) {
  test(`the boundary for ${name} is ${expected}`, () => {
    assert.equal(notesBoundary(shown, reported, refusal), expected);
  });
}

const REFUSALS: readonly (readonly [string, unknown, "unserved" | "changed" | null])[] = [
  ["a route the engine does not have", new ApiError("not found", 404), "unserved"],
  ["a method the engine does not allow", new ApiError("", 405), "unserved"],
  ["a route the engine has not built", new ApiError("", 501), "unserved"],
  ["a revision that is no longer current", new ApiError("proposal changed", 409), "changed"],
  ["a refused body", new ApiError("invalid note", 400), null],
  ["a lost connection", new TypeError("Failed to fetch"), null],
];

for (const [name, error, expected] of REFUSALS) {
  test(`${name} refuses notes as ${expected}`, () => {
    assert.equal(notesRefusal(error), expected);
  });
}

const PRIMARY: readonly (readonly [string, boolean, number, "send" | "approve"])[] = [
  ["a plan with no notes yet", true, 0, "approve"],
  ["a plan with a note", true, 1, "send"],
  ["an engine that takes no notes", false, 0, "approve"],
  ["an engine that refused notes already written", false, 2, "approve"],
];

for (const [name, isServed, count, expected] of PRIMARY) {
  test(`the one keycap for ${name} is ${expected}`, () => {
    assert.equal(primaryAction(isServed, count), expected);
  });
}

const SCHEMA_QUESTION: PlanQuestion = {
  id: "schema",
  question: "Which schema?",
  options: [
    { id: "v1", label: "v1" },
    { id: "v2", label: "v2" },
  ],
  recommended: "v2",
  node_id: "charge",
};
const ANSWER: NoteAnchor = { kind: "question", question_id: "schema", option_id: "v2" };

test("a plan's questions are read with their options and the stage they belong to", () => {
  assert.deepEqual(planQuestions([SCHEMA_QUESTION], ["charge", "banner"]), [SCHEMA_QUESTION]);
  assert.deepEqual(planQuestions(undefined, ["charge"]), []);
});

const BAD_QUESTIONS: readonly (readonly [string, unknown])[] = [
  ["one option", [{ ...SCHEMA_QUESTION, options: [{ id: "v1", label: "v1" }], recommended: undefined }]],
  ["nine options", [{ ...SCHEMA_QUESTION, options: Array.from({ length: 9 }, (_, index) => ({ id: `o${index}`, label: `Option ${index}` })), recommended: undefined }]],
  ["two options with one ID", [{ ...SCHEMA_QUESTION, options: [{ id: "v1", label: "v1" }, { id: "v1", label: "again" }], recommended: undefined }]],
  ["a recommendation that is not an option", [{ ...SCHEMA_QUESTION, recommended: "v3" }]],
  ["a stage the plan does not have", [{ ...SCHEMA_QUESTION, node_id: "deploy" }]],
  ["two questions with one ID", [SCHEMA_QUESTION, SCHEMA_QUESTION]],
  ["a blank question", [{ ...SCHEMA_QUESTION, question: "  " }]],
  ["a field the contract does not name", [{ ...SCHEMA_QUESTION, approved: true }]],
  ["something that is not a list", { schema: SCHEMA_QUESTION }],
];

for (const [name, questions] of BAD_QUESTIONS) {
  test(`questions with ${name} are refused`, () => {
    assert.throws(() => planQuestions(questions, ["charge"]), /does not understand/);
  });
}

test("one press answers a question as a row of its own, and a second press changes it in place", () => {
  const notes = [note(1, PART, "Run this first.")];
  const answered = withAnswer(notes, SCHEMA_QUESTION, SCHEMA_QUESTION.options[0]);
  assert.deepEqual(answered, [...notes, { id: 2, anchor: { ...ANSWER, option_id: "v1" }, target: "Which schema?", text: "v1" }]);
  const changed = withAnswer([...answered, note(3, PHRASE, "Two is enough.")], SCHEMA_QUESTION, SCHEMA_QUESTION.options[1]);
  assert.deepEqual(
    changed.map((row) => [row.id, row.text]),
    [
      [1, "Run this first."],
      [2, "v2"],
      [3, "Two is enough."],
    ],
  );
});

test("answers travel in the same submission as the notes", () => {
  const input = reviseInput("op", 1, [note(1, PART, "Run this first."), { id: 2, anchor: ANSWER, target: "Which schema?", text: "v2" }]);
  assert.deepEqual(input.notes[1], { anchor: ANSWER, text: "v2" });
  assert.ok(reviseInputSchema.safeParse(input).success);
});

test("a question takes one answer in a submission", () => {
  assert.equal(reviseInputSchema.safeParse({ operation_id: "op", revision: 1, notes: [{ anchor: ANSWER, text: "v2" }, { anchor: { ...ANSWER, option_id: "v1" }, text: "v1" }] }).success, false);
});

test("an answer without an option is refused", () => {
  assert.equal(reviseInputSchema.safeParse(at({ kind: "question", question_id: "schema" })).success, false);
});

const REGION_QUESTION: PlanQuestion = { ...SCHEMA_QUESTION, id: "region", question: "Which region?", recommended: undefined };
const ANSWERED_ONLY: readonly (readonly [string, readonly PlanQuestion[], readonly NoteAnchor[], boolean])[] = [
  ["every question answered and nothing else noted", [SCHEMA_QUESTION, REGION_QUESTION], [ANSWER, { ...ANSWER, question_id: "region" }], true],
  ["a question still open", [SCHEMA_QUESTION, REGION_QUESTION], [ANSWER], false],
  ["answers beside a note", [SCHEMA_QUESTION], [ANSWER, PART], false],
  ["a plan with no questions", [], [], false],
];

const range = (number: number, start: number, end: number): TextRange => ({ number, start, end, isWriting: false, isFocused: false });

test("plain text is one piece shown as it is", () => {
  const pieces = markedPieces(TEXT, []);
  assert.deepEqual(pieces, [{ kind: "text", start: 0, text: TEXT, depth: 0 }]);
  assert.equal(sourceOffset(pieces, 22), 22);
});

test("a marked phrase is tinted and its number follows its last word", () => {
  const twice = range(3, 22, 27);
  assert.deepEqual(markedPieces(TEXT, [twice]), [
    { kind: "text", start: 0, text: "Retry a failed charge ", depth: 0 },
    { kind: "text", start: 22, text: "twice", depth: 1 },
    { kind: "number", at: 27, range: twice },
    { kind: "text", start: 27, text: ", then hand the order to support.", depth: 0 },
  ]);
});

test("overlapping phrases tint their shared words twice and each keep the number at its own end", () => {
  const pieces = markedPieces(TEXT, [range(2, 22, 33), range(1, 15, 27)]);
  assert.deepEqual(
    pieces.map((piece) => (piece.kind === "text" ? [piece.text, piece.depth] : piece.range.number)),
    [["Retry a failed ", 0], ["charge ", 1], ["twice", 2], 1, [", then", 1], 2, [" hand the order to support.", 0]],
  );
});

test("phrases that end together show their numbers side by side in list order", () => {
  const pieces = markedPieces(TEXT, [range(2, 22, 27), range(1, 15, 27)]);
  assert.deepEqual(
    pieces.map((piece) => (piece.kind === "text" ? piece.text : piece.range.number)),
    ["Retry a failed ", "charge ", "twice", 1, 2, ", then hand the order to support."],
  );
});

test("a selection in the shown text maps back to the plan's own offsets", () => {
  const pieces = markedPieces(TEXT, [range(1, 22, 27)]);
  const shown = pieces.map(shownText).join("");
  assert.equal(shown, TEXT.replace("twice", `twice${MARK_SPACER}`));
  const then = shown.indexOf("then");
  assert.equal(sourceOffset(pieces, 0), 0);
  assert.equal(sourceOffset(pieces, 27), 27);
  assert.equal(sourceOffset(pieces, 28), 27, "a place inside a number's room is the end of its phrase");
  assert.equal(sourceOffset(pieces, then), 29);
  assert.equal(sourceOffset(pieces, then + 4), 33);
  assert.equal(sourceOffset(pieces, shown.length), TEXT.length);
});

test("a phrase still being selected takes no room, so the words do not move under the selection", () => {
  const pieces = markedPieces(TEXT, [{ ...range(4, 22, 27), isWriting: true }]);
  assert.equal(pieces.map(shownText).join(""), TEXT);
  assert.deepEqual(pieces[2], { kind: "number", at: 27, range: { ...range(4, 22, 27), isWriting: true } });
  assert.equal(sourceOffset(pieces, 33), 33);
});

test("every note's number is its place in the list, and the mark being written takes the next one", () => {
  const notes = [note(4, PART, "a"), note(7, PHRASE, "b")];
  assert.deepEqual(planMarks(notes, POINT, 7), [
    { number: 1, anchor: PART, isWriting: false, isFocused: false },
    { number: 2, anchor: PHRASE, isWriting: false, isFocused: true },
    { number: 3, anchor: POINT, isWriting: true, isFocused: false },
  ]);
  assert.deepEqual(planMarks([], null, null), []);
});

for (const [name, questions, anchors, expected] of ANSWERED_ONLY) {
  test(`a plan with ${name} is answered only: ${expected}`, () => {
    assert.equal(
      isAnsweredOnly(
        questions,
        anchors.map((anchor, index) => note(index + 1, anchor, "words")),
      ),
      expected,
    );
  });
}
