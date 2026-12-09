import { useEffect, useRef } from "react";
import type { DecisionModelClient } from "../decision-model-api";
import { mapLoadable, type Loadable } from "../ui/loadable";
import { questRouteView, type QuestRouteView } from "../ui/quest-route-rules";
import { useLoadable } from "../ui/use-loadable";
import type { TaskRecord } from "../workspace-api";

export function useQuestRoute(client: DecisionModelClient, quest: TaskRecord | null): { route: Loadable<QuestRouteView> | null; retry: () => void } {
  const questId = quest?.id ?? "";
  const route = useLoadable(quest ? (signal) => client.route(quest.id, signal) : null, `route:${questId}`);
  const { reload } = route;
  const updatedAt = quest?.updated_at_ms ?? 0;
  const seenQuest = useRef({ questId, updatedAt });
  useEffect(() => {
    const previous = seenQuest.current;
    seenQuest.current = { questId, updatedAt };
    if (previous.questId === questId && previous.updatedAt !== updatedAt) reload();
  }, [questId, updatedAt, reload]);
  return { route: quest ? mapLoadable(route.state, questRouteView) : null, retry: reload };
}
