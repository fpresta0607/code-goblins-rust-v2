import { useCallback, useMemo, useState } from "react";
import { createSettingsClient, type PendingUpdate } from "../settings-api";
import { loadableFromError } from "../ui/loadable";
import { useOperationPress } from "../use-operation-press";
import { usePolled } from "../use-polled";

const UPDATE_READ_INTERVAL_MS = 5 * 60_000;
const NO_UPDATES: readonly PendingUpdate[] = [];

const noticeKey = (update: PendingUpdate) => `${update.kind}:${update.id}:${update.part}:${update.available_version}`;

export function useUpdateNotice(token: string) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const readReportWhereServed = useCallback(
    (signal: AbortSignal) =>
      client.updates(signal).catch((error: unknown) => {
        if (loadableFromError(error).status === "unavailable") return null;
        throw error;
      }),
    [client],
  );
  const report = usePolled(readReportWhereServed, UPDATE_READ_INTERVAL_MS);
  const operation = useOperationPress<"update">();
  const [dismissedKeys, setDismissedKeys] = useState<ReadonlySet<string>>(() => new Set());
  const { refresh } = report;
  const updates = report.value?.updates ?? NO_UPDATES;
  return {
    updates: useMemo(() => updates.filter((update) => !dismissedKeys.has(noticeKey(update))), [updates, dismissedKeys]),
    isApplying: operation.busy !== null,
    failure: operation.failure?.message || report.error,
    apply: (update: PendingUpdate) => {
      void operation.press({ key: noticeKey(update), scope: "update" }, async (operationId) => {
        await client.applyUpdate(update, operationId);
        refresh();
      });
    },
    dismiss: () => setDismissedKeys((current) => new Set([...current, ...updates.map(noticeKey)])),
  };
}
