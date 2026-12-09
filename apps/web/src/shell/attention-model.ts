import { questionCopy, type Decision } from "../decision-queue.ts";
import type { CrewSources } from "./crew-model.ts";
import { summarizeDecision } from "./decision-copy.ts";
import { NEED_WORDS } from "./merge-train-model.ts";
import type { PreferenceStorage } from "./preferences.ts";

const APP_TITLE = "Goblins";

export const ANNOUNCED_STORAGE_KEY = "goblins-announced-cards";

export type AnnounceMoment = { isQuiet: boolean; isWindowFocused: boolean };

export type NotificationText = { title: string; body: string };

export function windowTitle(waitingCount: number): string {
  return waitingCount > 0 ? `(${waitingCount}) ${APP_TITLE}` : APP_TITLE;
}

export function announcement<Card extends { id: string }>(cards: readonly Card[], announcedIds: readonly string[], moment: AnnounceMoment): { announce: Card[]; remembered: string[] } {
  if (moment.isQuiet) return { announce: [], remembered: [...announcedIds] };
  return {
    announce: moment.isWindowFocused ? [] : cards.filter((card) => !announcedIds.includes(card.id)),
    remembered: cards.map((card) => card.id),
  };
}

export function readAnnounced(storage: Pick<PreferenceStorage, "getItem">): string[] {
  return (storage.getItem(ANNOUNCED_STORAGE_KEY) ?? "").split("\n").filter(Boolean);
}

export function persistAnnounced(ids: readonly string[], storage: Pick<PreferenceStorage, "setItem">): void {
  storage.setItem(ANNOUNCED_STORAGE_KEY, ids.join("\n"));
}

export function notificationText(decision: Decision, sources: CrewSources): NotificationText {
  const summary = summarizeDecision(decision, sources);
  switch (decision.kind) {
    case "question":
      return { title: summary.title, body: questionCopy(decision.question.prompt).question };
    case "plan":
      return { title: summary.persona === "ceo" ? "CEO" : "Goblin", body: summary.title };
    case "permission":
    case "approval":
      return { title: summary.title, body: summary.detail };
    case "landing": {
      const { projectId, need } = decision.landing;
      return { title: sources.projects.find((project) => project.id === projectId)?.name ?? projectId, body: NEED_WORDS[need] };
    }
  }
}
