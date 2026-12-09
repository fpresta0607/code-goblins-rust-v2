import test from "node:test";
import assert from "node:assert/strict";
import type { Show, ShowsPage } from "../shows-api.ts";
import { chatShows, isFoldedRun, latestPictures, MAX_OPEN_SHOWS, nextShowFeed, placeShows, type ShowFeed } from "./shows-model.ts";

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

test("the chat draws only shows the engine let into it", () => {
  const feed = nextShowFeed(null, page([show(1), show(2, { in_chat: false }), show(3)], 3));
  assert.deepEqual(seqs(chatShows(feed, false)), [1, 3]);
});

test("quiet shows are not drawn in the chat", () => {
  const feed = nextShowFeed(null, page([show(1)], 1, true));
  assert.deepEqual(chatShows(feed, false), []);
});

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

test(`up to ${MAX_OPEN_SHOWS} shows in a row stay open and one more folds the run`, () => {
  assert.equal(isFoldedRun(Array.from({ length: MAX_OPEN_SHOWS }, (_, index) => show(index + 1))), false);
  assert.equal(isFoldedRun(Array.from({ length: MAX_OPEN_SHOWS + 1 }, (_, index) => show(index + 1))), true);
});

test("a goblin's square shows its newest picture, the after of a pair, and ignores shows without one", () => {
  const shows = [
    show(1, { kind: "picture", piece: { kind: "picture", picture: PICTURE } }),
    show(2, { kind: "pair", piece: { kind: "pair", before: PICTURE, after: AFTER } }),
    show(3),
    show(4, { chat_id: "moss-chat", kind: "picture", piece: { kind: "picture", picture: PICTURE }, in_chat: false }),
  ];
  const pictures = latestPictures(shows);
  assert.deepEqual(pictures.get("pip-chat"), AFTER);
  assert.deepEqual(pictures.get("moss-chat"), PICTURE);
  assert.equal(pictures.get("fern-chat"), undefined);
});
