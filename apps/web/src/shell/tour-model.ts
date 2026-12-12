import { IDEAS, type IdeaId } from "../ui/help/help-content.ts";
import type { TileContent } from "./tile-layout.ts";

export type TourState = { kind: "unoffered" } | { kind: "card"; idea: IdeaId; isFirstRun: boolean } | { kind: "left" } | { kind: "finished" };
export type TourEvent = "offer" | "start" | "next" | "back" | "leave";
export type IdeaTarget = { kind: "ceo" } | { kind: "tile"; content: TileContent } | { kind: "away" };

export const IDEA_TARGETS: Readonly<Record<IdeaId, IdeaTarget>> = {
  ceo: { kind: "ceo" },
  quest: { kind: "tile", content: { kind: "quests", questId: null } },
  goblin: { kind: "tile", content: { kind: "launcher", anchorId: null, placement: "right" } },
  "command-center": { kind: "tile", content: { kind: "command-center" } },
  away: { kind: "away" },
};

export const TOUR_STORAGE_KEY = "goblins-tour";
const OFFERED = "offered";

export function nextTourState(state: TourState, event: TourEvent): TourState {
  switch (event) {
    case "offer":
    case "start":
      if (event === "offer" && state.kind !== "unoffered") return state;
      return { kind: "card", idea: IDEAS[0].id, isFirstRun: event === "offer" };
    case "back":
    case "next": {
      if (state.kind !== "card") return state;
      const index = IDEAS.findIndex((idea) => idea.id === state.idea);
      const following = IDEAS[event === "back" ? Math.max(0, index - 1) : index + 1];
      return following ? { ...state, idea: following.id } : { kind: "finished" };
    }
    case "leave":
      return state.kind === "card" ? { kind: "left" } : state;
  }
}

export function isTourShown(state: TourState): boolean {
  return state.kind === "card";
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
