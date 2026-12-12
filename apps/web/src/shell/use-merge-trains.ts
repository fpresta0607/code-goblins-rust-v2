import { useEffect, useMemo, useRef, useState } from "react";
import { createMergeTrainClient, type MergeTrainClient, type Removal } from "../merge-train-api";
import { failureMessage, loadableFromError } from "../ui/loadable";
import type { RemovalState } from "../ui/train/train-types";
import { useOperationPress } from "../use-operation-press";
import { usePolled } from "../use-polled";
import { nextTrainBook, NO_TRAIN_BOOK, withRemoval, type ProjectTrain, type TrainRead } from "./merge-train-model";
import { POLL_INTERVAL_MS } from "./use-shell-data";

const NO_TRAINS: readonly ProjectTrain[] = [];

async function readTrainOf(client: MergeTrainClient, projectId: string, signal: AbortSignal): Promise<TrainRead> {
  try {
    return { projectId, outcome: { kind: "read", train: await client.train(projectId, signal) } };
  } catch (error) {
    return { projectId, outcome: { kind: loadableFromError(error).status === "unavailable" ? "unserved" : "failed", message: failureMessage(error) } };
  }
}

export function useMergeTrains(token: string, projectIds: readonly string[]) {
  const client = useMemo(() => createMergeTrainClient(token), [token]);
  const book = useRef(NO_TRAIN_BOOK);
  const polled = usePolled(async (signal): Promise<readonly ProjectTrain[]> => {
    const reads = await Promise.all(projectIds.map((projectId) => readTrainOf(client, projectId, signal)));
    const next = nextTrainBook(book.current, reads);
    if (!signal.aborted) book.current = next;
    return next.trains;
  }, POLL_INTERVAL_MS);
  const { refresh } = polled;
  const operation = useOperationPress<string>();
  const holdOperation = useOperationPress<string>();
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
      (polled.value ?? NO_TRAINS).map((shown): ProjectTrain => (shown.train === null ? shown : { ...shown, train: [...removals.values()].reduce(withRemoval, shown.train) })),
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
  const holdControl = {
    busyProjectId: holdOperation.busy?.scope ?? null,
    failure: holdOperation.failure,
    setHold: (projectId: string, reason: string | null) =>
      holdOperation.press({ key: `train:${projectId}`, scope: projectId }, async () => {
        try {
          await client.setHold(projectId, reason);
        } finally {
          refresh();
        }
      }),
  };
  return { trains, removal, remove, holdControl, retry: refresh };
}

export type MergeTrains = ReturnType<typeof useMergeTrains>;
