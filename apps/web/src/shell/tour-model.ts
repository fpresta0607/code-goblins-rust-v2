import { IDEAS, type IdeaId } from "../ui/help/help-content.ts";

export type TourState = { kind: "unoffered" } | { kind: "offered" } | { kind: "card"; idea: IdeaId } | { kind: "left" } | { kind: "finished" };
export type TourEvent = "offer" | "start" | "next" | "leave";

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

export function readTour(storage: Pick<Storage, "getItem">): TourState {
  return storage.getItem(TOUR_STORAGE_KEY) === OFFERED ? { kind: "left" } : { kind: "unoffered" };
}

export function persistTour(state: TourState, storage: Pick<Storage, "setItem">): void {
  if (state.kind !== "unoffered") storage.setItem(TOUR_STORAGE_KEY, OFFERED);
}
