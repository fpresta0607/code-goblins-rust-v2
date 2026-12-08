import test from "node:test";
import assert from "node:assert/strict";
import { persistMode, readMode } from "../ui/composer-mode.ts";
import { IDEAS } from "../ui/help/help-content.ts";
import { listTiles, readTileLayout, serializeTileLayout } from "./tile-layout.ts";
import { IDEA_TARGETS, nextTourState, persistTour, readTour, TOUR_STORAGE_KEY, type IdeaTarget, type TourEvent, type TourState } from "./tour-model.ts";

type Step = TourEvent | "reload";
type Walked = { paths: number; cardsShown: number; finished: number };

const STEPS: readonly Step[] = ["offer", "start", "next", "leave", "reload"];
const BOUND = 8;
const UNOFFERED: TourState = { kind: "unoffered" };

function storageHolding(value: string | null) {
  const stored = new Map<string, string>(value === null ? [] : [[TOUR_STORAGE_KEY, value]]);
  return {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, written: string) => void stored.set(key, written),
    value: () => stored.get(TOUR_STORAGE_KEY) ?? null,
  };
}

function take(state: TourState, stored: string | null, step: Step): { state: TourState; stored: string | null } {
  const storage = storageHolding(stored);
  const next = step === "reload" ? readTour(storage) : nextTourState(state, step);
  persistTour(next, storage);
  return { state: next, stored: storage.value() };
}

function check(isKept: boolean, promise: string, path: readonly Step[]): void {
  if (!isKept) assert.fail(`${promise} after: ${path.join(" ")}`);
}

function targetExists(target: IdeaTarget): boolean {
  if (target.kind === "ceo") return true;
  if (target.kind === "mode") {
    const stored = new Map<string, string>();
    persistMode(target.mode, { setItem: (key, value) => void stored.set(key, value) });
    return readMode({ getItem: (key) => stored.get(key) ?? null }) === target.mode;
  }
  const layout = readTileLayout(serializeTileLayout({ root: { type: "tile", tile: { id: "press", content: target.content } }, maximizedId: null }));
  return JSON.stringify(listTiles(layout).map((tile) => tile.content)) === JSON.stringify([target.content]);
}

const isClosed = (state: TourState) => state.kind === "left" || state.kind === "finished";

function walk(state: TourState, stored: string | null, offers: number, isClosedSinceStart: boolean, path: readonly Step[], walked: Walked): void {
  walked.paths += 1;
  if (path.length === BOUND) return;
  for (const step of STEPS) {
    const taken = [...path, step];
    const next = take(state, stored, step);
    const offersNow = offers + (next.state.kind === "offered" && state.kind !== "offered" ? 1 : 0);
    check(offersNow <= 1, "the tour was offered twice", taken);
    if (state.kind === "card" && step === "leave") check(next.state.kind === "left", "leaving a card did not end the tour", taken);
    if (isClosedSinceStart && step !== "start") check(isClosed(next.state), "the tour came back by itself", taken);
    if (next.state.kind === "card") {
      const shown = next.state.idea;
      const idea = IDEAS.find((candidate) => candidate.id === shown);
      check(idea !== undefined && idea.press.trim().length > 0, "a card's press opens nothing Help lists", taken);
      check(targetExists(IDEA_TARGETS[shown]), "a card's press opens something the shell cannot show", taken);
      walked.cardsShown += 1;
    }
    if (next.state.kind === "finished") walked.finished += 1;
    walk(next.state, next.stored, offersNow, step !== "start" && (isClosedSinceStart || isClosed(next.state)), taken, walked);
  }
}

test(`every sequence of up to ${BOUND} events keeps the tour's promises`, () => {
  const walked: Walked = { paths: 0, cardsShown: 0, finished: 0 };
  walk(UNOFFERED, null, 0, false, [], walked);
  assert.equal(walked.paths, (STEPS.length ** (BOUND + 1) - 1) / (STEPS.length - 1));
  assert.ok(walked.cardsShown > 0 && walked.finished > 0, "the walk reaches the cards and the end");
});

test("the tour shows the five ideas in order, one card each, then finishes", () => {
  const shown: string[] = [];
  let state = nextTourState(UNOFFERED, "start");
  while (state.kind === "card") {
    shown.push(state.idea);
    state = nextTourState(state, "next");
  }
  assert.deepEqual(shown, ["ceo", "quest", "goblin", "command-center", "away"]);
  assert.equal(state.kind, "finished");
});

test("the quest card's press opens the Quests tile on its list", () => {
  assert.deepEqual(IDEA_TARGETS.quest, { kind: "tile", content: { kind: "quests", questId: null } });
});

test("the end of the first run offers the tour", () => {
  assert.deepEqual(nextTourState(UNOFFERED, "offer"), { kind: "offered" });
});

const ANY_STATE: readonly TourState[] = [UNOFFERED, { kind: "offered" }, { kind: "card", idea: "goblin" }, { kind: "left" }, { kind: "finished" }];

for (const state of ANY_STATE) {
  test(`Help starts the tour at the first card from ${state.kind}`, () => {
    assert.deepEqual(nextTourState(state, "start"), { kind: "card", idea: "ceo" });
  });
}

test("declining the offer leaves the tour", () => {
  assert.deepEqual(nextTourState({ kind: "offered" }, "leave"), { kind: "left" });
});

const STORED_CASES = [
  { stored: null, state: UNOFFERED },
  { stored: "offered", state: { kind: "left" } },
  { stored: "something else", state: UNOFFERED },
] as const;

for (const { stored, state } of STORED_CASES) {
  test(`a stored ${JSON.stringify(stored)} reads as ${state.kind}`, () => {
    assert.deepEqual(readTour(storageHolding(stored)), state);
  });
}

for (const state of ANY_STATE) {
  test(`a ${state.kind} tour stores ${state.kind === "unoffered" ? "nothing" : "that it was offered"}`, () => {
    const storage = storageHolding(null);
    persistTour(state, storage);
    assert.equal(storage.value(), state.kind === "unoffered" ? null : "offered");
  });
}
