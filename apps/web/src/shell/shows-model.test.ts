import test from "node:test";
import assert from "node:assert/strict";
import type { Show, ShowsPage } from "../shows-api.ts";
import type { ComposerMode } from "../ui/composer-mode.ts";
import { areShowsHeld, chatShows, explainRequest, goblinShows, latestFaces, nextShowFeed, placeShows, type ShowFeed } from "./shows-model.ts";

const PICTURE = { sha256: "a".repeat(64), width: 640, height: 400 };
const AFTER = { sha256: "b".repeat(64), width: 640, height: 400 };

const show = (seq: number, parts: Partial<Show> = {}): Show => ({
  seq,
  chat_id: "pip-chat",
  quest_id: null,
  stage: null,
  goblin: "Pip",
  origin: "goblin",
  kind: "route",
  line: "Pip chose a route.",
  caption: "Kept the old session table.",
  in_chat: true,
  created_at_ms: seq * 10,
  piece: { kind: "route" },
  ...parts,
});
const page = (shows: readonly Show[], lastSeq: number, isQuiet = false): ShowsPage => ({ shows: [...shows], lastSeq, isQuiet });
const seqs = (shows: readonly Show[]) => shows.map((item) => item.seq);
const turn = (id: string, at: number) => ({ id, created_at_ms: at });

test("where the engine serves no shows there is no feed", () => {
  assert.equal(nextShowFeed(null, null), null);
});

test("new shows join the feed in the engine's order, whatever order a page brings them in", () => {
  const first = nextShowFeed(null, page([show(2), show(1)], 2));
  const second = nextShowFeed(first, page([show(4), show(3)], 4));
  assert.deepEqual(seqs(second?.shows ?? []), [1, 2, 3, 4]);
  assert.equal(second?.lastSeq, 4);
});

test("a show that arrives twice is held once", () => {
  const first = nextShowFeed(null, page([show(1), show(2)], 2));
  const repeated = nextShowFeed(first, page([show(2), show(2), show(3)], 3));
  assert.deepEqual(seqs(repeated?.shows ?? []), [1, 2, 3]);
});

test("a reload reads every show once and in the same order as a page that held them all along", () => {
  const all = [show(1), show(2), show(3), show(4)];
  const live = [page(all.slice(0, 2), 2), page(all.slice(2), 4)].reduce<ShowFeed | null>((feed, next) => nextShowFeed(feed, next), null);
  const reloaded = nextShowFeed(null, page(all, 4));
  assert.deepEqual(seqs(reloaded?.shows ?? []), seqs(live?.shows ?? []));
});

test("the quiet switch follows the newest page", () => {
  const loud = nextShowFeed(null, page([show(1)], 1));
  assert.equal(nextShowFeed(loud, page([], 1, true))?.isQuiet, true);
});


test("quiet shows are not drawn in the chat", () => {
  const feed = nextShowFeed(null, page([show(1)], 1, true));
  assert.deepEqual(chatShows(feed, false), []);
});

const HELD_CASES: readonly (readonly [ComposerMode, boolean])[] = [
  ["ask", false],
  ["away", true],
  ["saving", true],
  ["unreadable", true],
  ["unknown", true],
  ["checking", true],
];

for (const [mode, isHeld] of HELD_CASES) {
  test(`with the Away switch ${mode}, shows are ${isHeld ? "held" : "drawn"}`, () => {
    assert.equal(areShowsHeld(mode), isHeld);
  });
}

test("while Away is on no show is drawn in the chat", () => {
  const feed = nextShowFeed(null, page([show(1), show(2)], 2));
  assert.deepEqual(chatShows(feed, true), []);
});

test("with no feed the chat has no shows", () => {
  assert.deepEqual(chatShows(null, false), []);
});

test("a show sits after the turn that was newest when it arrived", () => {
  const turns = [turn("owner-1", 100), turn("ceo-wake-2", 200), turn("owner-3", 300)];
  const placement = placeShows(turns, [show(1, { created_at_ms: 150 }), show(2, { created_at_ms: 200 }), show(3, { created_at_ms: 250 }), show(4, { created_at_ms: 900 })]);
  assert.deepEqual(seqs(placement.leading), []);
  assert.deepEqual(seqs(placement.afterTurn.get("owner-1") ?? []), [1]);
  assert.deepEqual(seqs(placement.afterTurn.get("ceo-wake-2") ?? []), [2, 3]);
  assert.deepEqual(seqs(placement.afterTurn.get("owner-3") ?? []), [4]);
});

test("a show older than every turn comes first", () => {
  const placement = placeShows([turn("owner-1", 100)], [show(1, { created_at_ms: 50 })]);
  assert.deepEqual(seqs(placement.leading), [1]);
  assert.equal(placement.afterTurn.size, 0);
});

test("two pages with the same shows and turns place them the same way", () => {
  const turns = [turn("a", 10), turn("b", 40)];
  const shows = [show(1), show(2), show(3), show(4), show(5)];
  const flatten = (placement: ReturnType<typeof placeShows>) => [seqs(placement.leading), ...turns.map((item) => seqs(placement.afterTurn.get(item.id) ?? []))];
  assert.deepEqual(flatten(placeShows(turns, shows)), flatten(placeShows(turns, [...shows].reverse())));
});

const progress = (seq: number, goblin: string, parts: Partial<Show> = {}): Show =>
  show(seq, { kind: "progress", goblin, caption: null, origin: "progress", stage: "Build", piece: { kind: "progress", stepsDone: 2, stepsTotal: 5, happened: "Unit tests passed", next: "Review" }, ...parts });
const explain = (seq: number): Show => show(seq, { kind: "explain", goblin: "Fern", piece: { kind: "explain", title: "Why the retry table survives a restart", body: "It lives on disk.", figure: null } });
test("asking the CEO to explain a show names the goblin, the quest and what it showed, in plain words", () => {
  assert.equal(explainRequest(show(1), "Session cleanup"), "Explain in plain words what Pip showed on Session cleanup: Kept the old session table.");
  assert.equal(explainRequest(progress(2, "Fern"), null), "Explain in plain words what Fern showed: Unit tests passed");
  assert.equal(explainRequest(explain(3), "Checkout retry"), "Explain in plain words what Fern showed on Checkout retry: Why the retry table survives a restart");
});

test("a goblin's square takes its face from its latest show: a picture, the after of a pair, a meter or a title, else its portrait", () => {
  const shows = [
    show(1, { kind: "picture", piece: { kind: "picture", picture: PICTURE } }),
    show(2, { kind: "pair", piece: { kind: "pair", before: PICTURE, after: AFTER } }),
    show(3, { chat_id: "moss-chat", kind: "picture", piece: { kind: "picture", picture: PICTURE }, in_chat: false }),
    progress(4, "Moss", { chat_id: "moss-chat" }),
    show(5, { chat_id: "rollo-chat", kind: "picture", piece: { kind: "picture", picture: PICTURE } }),
    show(6, { chat_id: "rollo-chat", kind: "chart", piece: { kind: "widget", widget: { version: 1, kind: "bar", title: "Suite", unit: "s", items: [{ label: "after", value: 12 }] } } }),
    { ...explain(7), chat_id: "fern-chat" },
  ];
  const faces = latestFaces(shows);
  assert.deepEqual(faces.get("pip-chat"), { kind: "picture", picture: AFTER });
  assert.deepEqual(faces.get("moss-chat"), { kind: "progress", stepsDone: 2, stepsTotal: 5, stage: "Build" });
  assert.equal(faces.get("rollo-chat"), null, "a chart is drawn in the theme or not at all, never as a picture of one theme");
  assert.deepEqual(faces.get("fern-chat"), { kind: "explain", title: "Why the retry table survives a restart" });
  assert.equal(faces.get("iris-chat"), undefined);
});

const CHANGE = { path: "src/auth/session.rs", added: 1, removed: 1, lines: [] };
const KIND_CASES: readonly Show[] = [
  show(1),
  show(2, { kind: "picture", piece: { kind: "picture", picture: PICTURE } }),
  show(3, { kind: "change", piece: { kind: "change", change: CHANGE } }),
  progress(4, "Fern"),
  explain(5),
];

for (const shown of KIND_CASES) {
  test(`a ${shown.kind} show reaches the chat only when the engine lets it in`, () => {
    const feed = nextShowFeed(null, page([shown, { ...shown, seq: 9, in_chat: false }], 9));
    assert.deepEqual(seqs(chatShows(feed, false)), [shown.seq]);
  });
}

test("a goblin's own tile draws every show of that goblin, in or out of the chat, held or quiet", () => {
  const feed = nextShowFeed(null, page([show(1), progress(2, "Pip", { in_chat: false }), show(3, { chat_id: "moss-chat" })], 3, true));
  assert.deepEqual(seqs(goblinShows(feed, "pip-chat")), [1, 2]);
  assert.deepEqual(goblinShows(null, "pip-chat"), []);
});
