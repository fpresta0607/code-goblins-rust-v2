import { useEffect, useMemo, useRef, useState } from "react";
import { createMergeTrainClient, type Removal } from "../merge-train-api";
import { loadableFromError, ready } from "../ui/loadable";
import type { RemovalState } from "../ui/train/train-types";
import { useOperationPress } from "../use-operation-press";
import { usePolled } from "../use-polled";
import { withRemoval, type ProjectTrain } from "./merge-train-model";
import { POLL_INTERVAL_MS } from "./use-shell-data";

const NOT_SERVED: readonly ProjectTrain[] = [];

export function useMergeTrains(token: string, projectIds: readonly string[]) {
  const client = useMemo(() => createMergeTrainClient(token), [token]);
  const isServed = useRef(true);
  const polled = usePolled(async (signal): Promise<readonly ProjectTrain[]> => {
    if (!isServed.current) return NOT_SERVED;
    const trains = await Promise.all(projectIds.map(async (projectId): Promise<ProjectTrain> => ({ projectId, state: await client.train(projectId, signal).then(ready, loadableFromError) })));
    if (trains.some((train) => train.state.status === "unavailable")) {
      isServed.current = false;
      return NOT_SERVED;
    }
    return trains;
  }, POLL_INTERVAL_MS);
  const { refresh } = polled;
  const operation = useOperationPress<string>();
  const [removals, setRemovals] = useState<ReadonlyMap<string, Removal>>(() => new Map());

  const projectKey = projectIds.join("\n");
  const askedKey = useRef(projectKey);
  useEffect(() => {
    if (askedKey.current === projectKey) return;
    askedKey.current = projectKey;
    refresh();
  }, [projectKey, refresh]);

  const trains = useMemo(
    () =>
      (polled.value ?? NOT_SERVED).map((train): ProjectTrain => {
        const { state } = train;
        if (state.status !== "ready") return train;
        const data = [...removals.values()].reduce(withRemoval, state.data);
        return { ...train, state: ready(data) };
      }),
    [polled.value, removals],
  );

  const remove = (entryId: string) => {
    void operation.press({ key: `remove:${entryId}`, scope: entryId }, async () => {
      try {
        const removal = await client.remove(entryId);
        setRemovals((current) => new Map(current).set(removal.id, removal));
      } finally {
        refresh();
      }
    });
  };

  const removal: RemovalState = { busyEntryId: operation.busy?.scope ?? null, failure: operation.failure && { entryId: operation.failure.scope, message: operation.failure.message } };
  return { trains, removal, remove, retry: refresh };
}

export type MergeTrains = ReturnType<typeof useMergeTrains>;
