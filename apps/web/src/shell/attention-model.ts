import { questionCopy, type Decision } from "../decision-queue.ts";
import type { CrewSources } from "./crew-model.ts";
import { projectTitle, summarizeDecision } from "./decision-copy.ts";
import { NEED_WORDS } from "./merge-train-model.ts";
import type { PreferenceStorage } from "./preferences.ts";

const APP_TITLE = "Goblins";

export const ANNOUNCED_STORAGE_KEY = "goblins-announced-cards";

export type AnnounceMoment = { isQuiet: boolean; isWindowFocused: boolean };

export type NotificationText = { title: string; body: string };

export function windowTitle(waitingCount: number): string {
  return waitingCount > 0 ? `(${waitingCount}) ${APP_TITLE}` : APP_TITLE;
}

export function announcementKey(decision: Decision): string {
  if (decision.kind === "event" && decision.card.kind === "review") return `${decision.id}:awaiting_owner`;
  if (decision.kind === "landing") return `${decision.id}:${decision.landing.need}`;
  if (decision.kind === "sign-in") return `${decision.id}:${decision.card.created_at_ms}`;
  return decision.id;
}

export function announcement<Card extends { id: string; announcedAs: string }>(cards: readonly Card[], announcedIds: readonly string[], moment: AnnounceMoment): { announce: Card[]; remembered: string[] } {
  if (moment.isQuiet) return { announce: [], remembered: [...announcedIds] };
  const isAnnounced = (card: Card) => announcedIds.includes(card.announcedAs) || announcedIds.includes(card.id);
  return {
    announce: moment.isWindowFocused ? [] : cards.filter((card) => !isAnnounced(card)),
    remembered: cards.map((card) => card.announcedAs),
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
    case "event":
    case "permission":
    case "approval":
    case "decision-model":
    case "sign-in":
    case "elicitation":
    case "spend":
    case "budget":
    case "unreadable":
      return { title: summary.title, body: summary.detail };
    case "landing": {
      const { projectId, need } = decision.landing;
      return { title: projectTitle(projectId, sources), body: NEED_WORDS[need] };
    }
    case "key":
      return { title: projectTitle(decision.card.project_id, sources), body: summary.detail };
  }
}
