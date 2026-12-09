import { useEffect, useRef } from "react";
import type { OverlapClient, QuestEdits } from "../overlap-api";
import type { DecisionState } from "../ui/quests/edit-types";
import type { Loadable } from "../ui/loadable";
import { useLoadable } from "../ui/use-loadable";
import { useOperationPress } from "../use-operation-press";
import type { TaskRecord } from "../workspace-api";
import { withDecidedOverlap } from "./overlap-model";

type QuestEditsData = {
  edits: Loadable<QuestEdits>;
  decision: DecisionState;
  decide: (overlapId: string, continues: string, reason: string) => void;
  retry: () => void;
};

export function useQuestEdits(client: OverlapClient, quest: TaskRecord | null): QuestEditsData {
  const questId = quest?.id ?? "";
  const edits = useLoadable(quest ? (signal) => client.edits(quest.id, signal) : null, `edits:${questId}`);
  const { reload, replace } = edits;
  const operation = useOperationPress<string>();
  const shown = useRef(edits.state);
  useEffect(() => {
    shown.current = edits.state;
  }, [edits.state]);

  const updatedAt = quest?.updated_at_ms ?? 0;
  const seenQuest = useRef({ questId, updatedAt });
  useEffect(() => {
    const previous = seenQuest.current;
    seenQuest.current = { questId, updatedAt };
    if (previous.questId === questId && previous.updatedAt !== updatedAt) reload();
  }, [questId, updatedAt, reload]);

  const decide = (overlapId: string, continues: string, reason: string) => {
    void operation.press({ key: `${overlapId}:${continues}:${reason}`, scope: overlapId }, async () => {
      try {
        const decided = await client.decide(overlapId, continues, reason);
        if (shown.current.status === "ready") replace(withDecidedOverlap(shown.current.data, decided));
      } finally {
        reload();
      }
    });
  };

  return {
    edits: edits.state,
    decision: { busyOverlapId: operation.busy?.scope ?? null, failure: operation.failure && { overlapId: operation.failure.scope, message: operation.failure.message } },
    decide,
    retry: reload,
  };
}
