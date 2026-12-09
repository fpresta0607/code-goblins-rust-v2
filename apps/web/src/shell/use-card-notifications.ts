import { useEffect, useRef } from "react";
import type { Decision } from "../decision-queue";
import { announcement, announcementKey, notificationText, persistAnnounced, readAnnounced } from "./attention-model";
import type { CrewSources } from "./crew-model";
import { PREFERENCES } from "./preferences";

const NOTIFICATION_ICON = "/assets/app/goblin-192.png";

type CardNotificationsOptions = {
  queue: readonly Decision[];
  isRead: boolean;
  isQuiet: boolean;
  crewSources: CrewSources;
  onOpen: (decisionId: string) => void;
};

export function useCardNotifications({ queue, isRead, isQuiet, crewSources, onOpen }: CardNotificationsOptions) {
  const open = useRef(onOpen);
  useEffect(() => {
    open.current = onOpen;
  });
  useEffect(() => {
    if (!isRead) return;
    const cards = queue.map((decision) => ({ id: decision.id, announcedAs: announcementKey(decision), decision }));
    const { announce, remembered } = announcement(cards, readAnnounced(PREFERENCES), { isQuiet, isWindowFocused: document.hasFocus() });
    persistAnnounced(remembered, PREFERENCES);
    if (!("Notification" in window) || Notification.permission !== "granted") return;
    for (const { decision } of announce) {
      const text = notificationText(decision, crewSources);
      const notification = new Notification(text.title, { body: text.body, tag: decision.id, icon: NOTIFICATION_ICON });
      notification.onclick = () => {
        window.focus();
        notification.close();
        open.current(decision.id);
      };
    }
  }, [queue, isRead, isQuiet, crewSources]);
}
