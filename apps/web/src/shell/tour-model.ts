import type { ComposerMode } from "../ui/composer-mode.ts";
import { IDEAS, type IdeaId } from "../ui/help/help-content.ts";
import type { TileContent } from "./tile-layout.ts";

export type TourState = { kind: "unoffered" } | { kind: "offered" } | { kind: "card"; idea: IdeaId } | { kind: "left" } | { kind: "finished" };
export type TourEvent = "offer" | "start" | "next" | "leave";
export type IdeaTarget = { kind: "ceo" } | { kind: "tile"; content: TileContent } | { kind: "mode"; mode: ComposerMode };

export const IDEA_TARGETS: Readonly<Record<IdeaId, IdeaTarget>> = {
  ceo: { kind: "ceo" },
  quest: { kind: "tile", content: { kind: "quests", questId: null } },
  goblin: { kind: "tile", content: { kind: "launcher", anchorId: null, placement: "right" } },
  "command-center": { kind: "tile", content: { kind: "command-center" } },
  away: { kind: "mode", mode: "away" },
};

export const TOUR_STORAGE_KEY = "goblins-tour";
const OFFERED = "offered";

export function nextTourState(state: TourState, event: TourEvent): TourState {
  switch (event) {
    case "offer":
      return state.kind === "unoffered" ? { kind: "offered" } : state;
    case "start":
      return { kind: "card", idea: IDEAS[0].id };
    case "next": {
      if (state.kind !== "card") return state;
      const following = IDEAS.at(IDEAS.findIndex((idea) => idea.id === state.idea) + 1);
      return following ? { kind: "card", idea: following.id } : { kind: "finished" };
    }
    case "leave":
      return state.kind === "offered" || state.kind === "card" ? { kind: "left" } : state;
  }
}

export function isTourShown(state: TourState): boolean {
  return state.kind === "offered" || state.kind === "card";
}

export function offerTour(state: TourState, storage: Pick<Storage, "getItem">): TourState {
  return nextTourState(state.kind === "unoffered" ? readTour(storage) : state, "offer");
}

export function readTour(storage: Pick<Storage, "getItem">): TourState {
  return storage.getItem(TOUR_STORAGE_KEY) === OFFERED ? { kind: "left" } : { kind: "unoffered" };
}

export function persistTour(state: TourState, storage: Pick<Storage, "setItem">): void {
  if (state.kind !== "unoffered") storage.setItem(TOUR_STORAGE_KEY, OFFERED);
}
