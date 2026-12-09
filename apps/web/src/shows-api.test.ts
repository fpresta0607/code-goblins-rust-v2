import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { ApiError } from "./client.ts";
import { createShowsClient, readShow, readShowsPage } from "./shows-api.ts";

const DIGEST = "c".repeat(64);
const OTHER_DIGEST = "d".repeat(64);
const PICTURE = { sha256: DIGEST, width: 640, height: 400 };
const DIAGRAM = { version: 1, kind: "diagram", title: "Login flow", nodes: [{ id: "web", label: "Web", x: 0, y: 0 }, { id: "api", label: "API", x: 100, y: 0 }], edges: [{ from: "web", to: "api" }] };
const CHART = { version: 1, kind: "bar", title: "Suite time", unit: "s", items: [{ label: "before", value: 41 }, { label: "after", value: 12 }] };
const EXPLAIN = { title: "Why the retry table must survive a restart", body: "A retry table is a list of payments to try again.\nIt now lives on disk, so a restart only pauses it." };
const PROGRESS = { steps_done: 2, steps_total: 5, happened: "Unit tests passed", next: "Review by Moss" };
const CHANGE = { path: "src/auth/session.rs", added: 2, removed: 1, lines: [{ tone: "remove", text: "let at = expiry;" }, { tone: "add", text: "let at = expiry - 60;" }] };

const record = (parts: Record<string, unknown> = {}) => ({
  seq: 7,
  chat_id: "pip-chat",
  quest_id: "login-fix",
  stage: "Build",
  goblin: "Pip",
  origin: "goblin",
  kind: "picture",
  line: "Look at this, Overlord.",
  caption: "The sign-in page after the fix.",
  pictures: [PICTURE],
  widget: null,
  change: null,
  in_chat: true,
  created_at_ms: 1000,
  ...parts,
});

const KINDS: readonly { name: string; parts: Record<string, unknown>; piece: string }[] = [
  { name: "a picture", parts: {}, piece: "picture" },
  { name: "a before and after", parts: { kind: "pair", pictures: [PICTURE, { ...PICTURE, sha256: OTHER_DIGEST }] }, piece: "pair" },
  { name: "a diagram drawn by the goblin", parts: { kind: "diagram", pictures: [], widget: DIAGRAM }, piece: "widget" },
  { name: "a diagram as a picture", parts: { kind: "diagram" }, piece: "picture" },
  { name: "a chart", parts: { kind: "chart", pictures: [], widget: CHART }, piece: "widget" },
  { name: "a change", parts: { kind: "change", pictures: [], change: CHANGE }, piece: "change" },
  { name: "a route", parts: { kind: "route", pictures: [] }, piece: "route" },
  { name: "an explanation in words alone", parts: { kind: "explain", pictures: [], explain: EXPLAIN }, piece: "explain" },
  { name: "an explanation with a diagram under it", parts: { kind: "explain", pictures: [], explain: EXPLAIN, widget: DIAGRAM }, piece: "explain" },
  { name: "an explanation with a picture under it", parts: { kind: "explain", explain: EXPLAIN }, piece: "explain" },
  { name: "a progress check with steps", parts: { kind: "progress", pictures: [], progress: PROGRESS }, piece: "progress" },
  { name: "a progress check by stage alone", parts: { kind: "progress", pictures: [], progress: { ...PROGRESS, steps_done: null, steps_total: null } }, piece: "progress" },
  { name: "a progress check the engine made with no caption", parts: { kind: "progress", origin: "progress", caption: null, pictures: [], progress: PROGRESS }, piece: "progress" },
];

test("an explanation keeps its title, its body on its lines and the diagram under it", () => {
  const show = readShow(record({ kind: "explain", pictures: [], explain: EXPLAIN, widget: DIAGRAM }));
  assert.ok(show?.piece.kind === "explain");
  assert.deepEqual([show.piece.title, show.piece.body, show.piece.figure?.kind], [EXPLAIN.title, EXPLAIN.body, "widget"]);
});

test("a progress check keeps how far the quest is, what happened and what comes next", () => {
  const show = readShow(record({ kind: "progress", origin: "progress", caption: null, pictures: [], progress: PROGRESS }));
  assert.ok(show?.piece.kind === "progress");
  assert.deepEqual(show.piece, { kind: "progress", stepsDone: 2, stepsTotal: 5, happened: "Unit tests passed", next: "Review by Moss" });
  assert.equal(show.caption, null);
});

for (const { name, parts, piece } of KINDS) {
  test(`${name} is read as its piece`, () => {
    assert.equal(readShow(record(parts))?.piece.kind, piece);
  });
}

test("a show keeps who, where and when as the engine recorded them", () => {
  const show = readShow(record());
  assert.ok(show);
  assert.deepEqual(
    { seq: show.seq, chat: show.chat_id, quest: show.quest_id, stage: show.stage, goblin: show.goblin, line: show.line, caption: show.caption, inChat: show.in_chat, at: show.created_at_ms },
    { seq: 7, chat: "pip-chat", quest: "login-fix", stage: "Build", goblin: "Pip", line: "Look at this, Overlord.", caption: "The sign-in page after the fix.", inChat: true, at: 1000 },
  );
});

test("the CEO may say in a sentence or two, up to 240 characters, why a show matters", () => {
  const line = `Rollo fixed the checkout retry. ${"This is what a customer sees now instead of an error page. ".repeat(4)}`.slice(0, 240);
  assert.equal(readShow(record({ line }))?.line, line);
});

test("a pair keeps its order: the first picture is before, the second after", () => {
  const show = readShow(record({ kind: "pair", pictures: [PICTURE, { ...PICTURE, sha256: OTHER_DIGEST }] }));
  assert.ok(show?.piece.kind === "pair");
  assert.deepEqual([show.piece.before.sha256, show.piece.after.sha256], [DIGEST, OTHER_DIGEST]);
});

test("a picture is addressed by its digest alone, and an address sent beside it is never kept", () => {
  const show = readShow(record({ pictures: [{ ...PICTURE, url: "https://example.org/shot.png" }] }));
  assert.ok(show?.piece.kind === "picture");
  assert.deepEqual(show.piece.picture, PICTURE);
});

const REFUSED: readonly { name: string; parts: Record<string, unknown> }[] = [
  { name: "a caption longer than one line of 180 characters", parts: { caption: "x".repeat(181) } },
  { name: "a caption that breaks the line", parts: { caption: "First line\nsecond line" } },
  { name: "an empty caption", parts: { caption: "" } },
  { name: "a CEO line longer than 240 characters", parts: { line: "y".repeat(241) } },
  { name: "three pictures", parts: { pictures: [PICTURE, PICTURE, PICTURE] } },
  { name: "a picture with no picture", parts: { pictures: [] } },
  { name: "a pair with one picture", parts: { kind: "pair" } },
  { name: "a picture with a malformed digest", parts: { pictures: [{ ...PICTURE, sha256: "not-a-digest" }] } },
  { name: "a picture larger than the screen allows", parts: { pictures: [{ ...PICTURE, width: 9000 }] } },
  { name: "a picture of no size", parts: { pictures: [{ ...PICTURE, height: 0 }] } },
  { name: "a picture named by an address", parts: { pictures: [{ url: "https://example.org/shot.png", width: 640, height: 400 }] } },
  { name: "a widget of markup", parts: { kind: "chart", pictures: [], widget: { version: 1, kind: "html", title: "Page", body: "<script>alert(1)</script>" } } },
  { name: "a widget with a field the schema does not know", parts: { kind: "chart", pictures: [], widget: { ...CHART, script: "alert(1)" } } },
  { name: "a chart that is a diagram", parts: { kind: "chart", pictures: [], widget: DIAGRAM } },
  { name: "a diagram that is a chart", parts: { kind: "diagram", pictures: [], widget: CHART } },
  { name: "a chart that is a picture widget", parts: { kind: "chart", pictures: [], widget: { version: 1, kind: "image", title: "Shot", path: "shot.png", sha256: DIGEST } } },
  { name: "a picture that also carries a widget", parts: { widget: CHART } },
  { name: "a change outside the worktree", parts: { kind: "change", pictures: [], change: { ...CHANGE, path: "../etc/passwd" } } },
  { name: "a change with no lines", parts: { kind: "change", pictures: [], change: { ...CHANGE, lines: [] } } },
  { name: "a change with no change", parts: { kind: "change", pictures: [] } },
  { name: "a route that carries a picture", parts: { kind: "route" } },
  { name: "a kind the screen does not draw", parts: { kind: "video" } },
  { name: "an origin the engine does not name", parts: { origin: "browser" } },
  { name: "no word on whether it reaches the chat", parts: { in_chat: undefined } },
  { name: "a goblin with no name", parts: { goblin: "" } },
  { name: "no caption from a goblin", parts: { caption: null } },
  { name: "an explanation with no words", parts: { kind: "explain", pictures: [] } },
  { name: "an explanation titled past 80 characters", parts: { kind: "explain", pictures: [], explain: { ...EXPLAIN, title: "t".repeat(81) } } },
  { name: "an explanation longer than 600 characters", parts: { kind: "explain", pictures: [], explain: { ...EXPLAIN, body: "b".repeat(601) } } },
  { name: "an explanation under a chart", parts: { kind: "explain", pictures: [], explain: EXPLAIN, widget: CHART } },
  { name: "explaining words on a picture show", parts: { explain: EXPLAIN } },
  { name: "a progress check with no progress", parts: { kind: "progress", pictures: [] } },
  { name: "a progress check past its own total", parts: { kind: "progress", pictures: [], progress: { ...PROGRESS, steps_done: 6 } } },
  { name: "a progress check with half its count", parts: { kind: "progress", pictures: [], progress: { ...PROGRESS, steps_total: null } } },
  { name: "a progress check with more steps than a meter holds", parts: { kind: "progress", pictures: [], progress: { ...PROGRESS, steps_total: 25 } } },
  { name: "a progress check that carries a picture", parts: { kind: "progress", progress: PROGRESS } },
];

for (const { name, parts } of REFUSED) {
  test(`a show with ${name} is refused`, () => {
    assert.equal(readShow(record(parts)), null);
  });
}

test("a page keeps the readable shows, and moves past refused ones so they are not asked for again", () => {
  const page = readShowsPage({ shows: [record({ seq: 3 }), record({ seq: 5, caption: "" }), { seq: "six" }, record({ seq: 4 })], quiet: false }, 2);
  assert.deepEqual(page.shows.map((show) => show.seq), [3, 4]);
  assert.equal(page.lastSeq, 5);
  assert.equal(page.isQuiet, false);
});

test("an empty page keeps the place it was asked from", () => {
  assert.equal(readShowsPage({ shows: [], quiet: true }, 9).lastSeq, 9);
});

test("a page without the quiet switch is not understood", () => {
  assert.throws(() => readShowsPage({ shows: [] }, 0));
});

type Call = { path: string; options: RequestInit };

async function withResponses(responses: readonly Response[], run: (calls: Call[]) => Promise<void>) {
  const calls: Call[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, options) => {
    calls.push({ path: String(input), options: options ?? {} });
    return responses[calls.length - 1];
  };
  try {
    await run(calls);
  } finally {
    globalThis.fetch = original;
  }
}

const client = createShowsClient("token");
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const PNG = new Uint8Array(Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8ioAAAAASUVORK5CYII=", "base64"));
const PNG_DIGEST = createHash("sha256").update(PNG).digest("hex");
const pictureResponse = (type: string) => new Response(PNG, { headers: { "content-type": type, "x-goblins-sha256": PNG_DIGEST, "x-goblins-image-width": "1", "x-goblins-image-height": "1" } });

test("shows are read after the last one this screen holds", async () => {
  await withResponses([json({ shows: [record({ seq: 12 })], quiet: false })], async (calls) => {
    const page = await client.shows(11);
    assert.deepEqual(page.shows.map((show) => show.seq), [12]);
    assert.equal(calls[0].path, "/v2/shows?after_seq=11");
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), "token");
  });
});

test("where the engine does not serve shows the read says so", async () => {
  await withResponses([json({ error: "not found" }, 404)], async () => {
    await assert.rejects(client.shows(0), (error: unknown) => error instanceof ApiError && error.status === 404);
  });
});

test("a show's picture is fetched by its digest and checked against it", async () => {
  await withResponses([pictureResponse("image/png")], async (calls) => {
    const picture = await client.picture(PNG_DIGEST);
    assert.equal(picture.sha256, PNG_DIGEST);
    assert.equal(calls[0].path, `/v2/shows/pictures/${PNG_DIGEST}`);
  });
});

test("a picture whose bytes belong to another digest is refused", async () => {
  await withResponses([pictureResponse("image/png")], async () => {
    await assert.rejects(client.picture(DIGEST));
  });
});

for (const type of ["image/svg+xml", "text/html", "image/gif"]) {
  test(`a picture served as ${type} is refused`, async () => {
    await withResponses([pictureResponse(type)], async () => {
      await assert.rejects(client.picture(PNG_DIGEST));
    });
  });
}

test("quieting shows puts the switch and reads back what the engine kept", async () => {
  await withResponses([json({ quiet: true })], async (calls) => {
    assert.equal(await client.setQuiet(true), true);
    assert.equal(calls[0].path, "/v2/shows/quiet");
    assert.equal(calls[0].options.method, "PUT");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { quiet: true });
  });
});

test("a refused switch keeps the engine's words", async () => {
  await withResponses([json({ error: "shows are held while Away" }, 409)], async () => {
    await assert.rejects(client.setQuiet(false), (error: unknown) => error instanceof ApiError && error.message === "shows are held while Away");
  });
});
