import test from "node:test";
import assert from "node:assert/strict";
import { persistMode, readMode } from "../ui/composer-mode.ts";
import { IDEAS } from "../ui/help/help-content.ts";
import { listTiles, readTileLayout, serializeTileLayout } from "./tile-layout.ts";
import { IDEA_TARGETS, isTourShown, nextTourState, offerTour, persistTour, readTour, TOUR_STORAGE_KEY, type IdeaTarget, type TourEvent, type TourState } from "./tour-model.ts";

type Event = TourEvent | "reload";
type Step = { tab: number; event: Event };
type Tab = { state: TourState; isClosedSinceStart: boolean };
type Walked = { paths: number; cardsShown: number; finished: number };

const EVENTS: readonly Event[] = ["offer", "start", "next", "leave", "reload"];
const UNOFFERED: TourState = { kind: "unoffered" };
const MAX_PRESS_WORDS = 2;

function storageHolding(value: string | null) {
  const stored = new Map<string, string>(value === null ? [] : [[TOUR_STORAGE_KEY, value]]);
  return {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, written: string) => void stored.set(key, written),
    value: () => stored.get(TOUR_STORAGE_KEY) ?? null,
  };
}

function take(state: TourState, stored: string | null, event: Event): { state: TourState; stored: string | null } {
  const storage = storageHolding(stored);
  const next = event === "reload" ? readTour(storage) : event === "offer" ? offerTour(state, storage) : nextTourState(state, event);
  persistTour(next, storage);
  return { state: next, stored: storage.value() };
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

function check(isKept: boolean, promise: string, path: readonly Step[]): void {
  if (!isKept) assert.fail(`${promise} after: ${path.map((step) => `${step.event}@${step.tab}`).join(" ")}`);
}

const isClosed = (state: TourState) => state.kind === "left" || state.kind === "finished";

function walk(tabs: readonly Tab[], stored: string | null, offers: number, bound: number, path: readonly Step[], walked: Walked): void {
  walked.paths += 1;
  if (path.length === bound) return;
  tabs.forEach((tab, index) => {
    for (const event of EVENTS) {
      const taken = [...path, { tab: index, event }];
      const next = take(tab.state, stored, event);
      const offersNow = offers + (next.state.kind === "offered" && tab.state.kind !== "offered" ? 1 : 0);
      check(offersNow <= 1, "the tour was offered twice", taken);
      if (tab.state.kind === "card" && event === "leave") check(next.state.kind === "left", "leaving a card did not end the tour", taken);
      if (tab.isClosedSinceStart && event !== "start") check(isClosed(next.state), "the tour came back by itself", taken);
      if (next.state.kind === "card") {
        const shown = next.state.idea;
        check(IDEAS.some((idea) => idea.id === shown), "a card shows an idea Help does not list", taken);
        check(targetExists(IDEA_TARGETS[shown]), "a card's press opens something the shell cannot show", taken);
        walked.cardsShown += 1;
      }
      if (next.state.kind === "finished") walked.finished += 1;
      const moved: Tab = { state: next.state, isClosedSinceStart: event !== "start" && (tab.isClosedSinceStart || isClosed(next.state)) };
      walk(
        tabs.map((other, otherIndex) => (otherIndex === index ? moved : other)),
        next.stored,
        offersNow,
        bound,
        taken,
        walked,
      );
    }
  });
}

const WALKS = [
  { tabs: 1, bound: 8 },
  { tabs: 2, bound: 6 },
] as const;

for (const { tabs, bound } of WALKS) {
  test(`every sequence of up to ${bound} events across ${tabs} tab${tabs === 1 ? "" : "s"} sharing storage keeps the tour's promises`, () => {
    const walked: Walked = { paths: 0, cardsShown: 0, finished: 0 };
    const branches = tabs * EVENTS.length;
    walk(Array.from({ length: tabs }, () => ({ state: UNOFFERED, isClosedSinceStart: false })), null, 0, bound, [], walked);
    assert.equal(walked.paths, (branches ** (bound + 1) - 1) / (branches - 1));
    assert.ok(walked.cardsShown > 0 && walked.finished > 0, "the walk reaches the cards and the end");
  });
}

test("a second tab that was open before the first offered the tour does not offer it again", () => {
  const storage = storageHolding(null);
  const first = offerTour(readTour(storage), storage);
  const second = readTour(storage);
  persistTour(first, storage);
  assert.equal(first.kind, "offered");
  assert.equal(offerTour(second, storage).kind, "left");
});

test("every card's press is labelled in two words or fewer and opens what Help's entry for that idea opens", () => {
  for (const idea of IDEAS) {
    const words = idea.press.trim().split(/\s+/);
    assert.ok(words[0] !== "" && words.length <= MAX_PRESS_WORDS, idea.id);
    assert.ok(targetExists(IDEA_TARGETS[idea.id]), idea.id);
  }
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
  assert.deepEqual(offerTour(UNOFFERED, storageHolding(null)), { kind: "offered" });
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
  const isShown = state.kind === "offered" || state.kind === "card";
  test(`a ${state.kind} tour is ${isShown ? "shown, so Escape leaves it first" : "not shown"}`, () => {
    assert.equal(isTourShown(state), isShown);
  });
}

for (const state of ANY_STATE) {
  test(`a ${state.kind} tour stores ${state.kind === "unoffered" ? "nothing" : "that it was offered"}`, () => {
    const storage = storageHolding(null);
    persistTour(state, storage);
    assert.equal(storage.value(), state.kind === "unoffered" ? null : "offered");
  });
}
