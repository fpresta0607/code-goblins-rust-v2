import { useMemo, useState } from "react";
import { createSettingsClient, type PendingUpdate } from "../settings-api";
import { errorMessage, usePolled } from "../use-polled";

const UPDATE_READ_INTERVAL_MS = 5 * 60_000;
const NO_UPDATES: readonly PendingUpdate[] = [];

const noticeKey = (update: PendingUpdate) => `${update.kind}:${update.id}:${update.available_version}`;

export function useUpdateNotice(token: string) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const report = usePolled(client.updates, UPDATE_READ_INTERVAL_MS);
  const [dismissedKeys, setDismissedKeys] = useState<ReadonlySet<string>>(() => new Set());
  const [failure, setFailure] = useState("");
  const { refresh } = report;
  const updates = report.value?.updates ?? NO_UPDATES;
  return {
    updates: useMemo(() => updates.filter((update) => !dismissedKeys.has(noticeKey(update))), [updates, dismissedKeys]),
    failure,
    apply: (update: PendingUpdate) => {
      setFailure("");
      client.applyUpdate(update, crypto.randomUUID()).then(refresh, (error: unknown) => setFailure(errorMessage(error)));
    },
    dismiss: () => setDismissedKeys((current) => new Set([...current, ...updates.map(noticeKey)])),
  };
}
