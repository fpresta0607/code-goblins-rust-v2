import { useMemo, useState } from "react";
import { createSettingsClient, type PendingUpdate } from "../settings-api";
import { errorMessage, usePolled } from "../use-polled";

// The update checker is slow, so its report is read rarely.
const UPDATE_READ_INTERVAL_MS = 5 * 60_000;
const NO_UPDATES: readonly PendingUpdate[] = [];

const noticeKey = (update: PendingUpdate) => `${update.kind}:${update.id}:${update.available_version}`;

/** What the update checker reports, for the one notice the shell shows. While the engine serves no report
 * there is nothing to show; a read that fails is shown where updates are listed, in Settings. */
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
    /** Sent once under its own operation. A failure is shown, never retried by itself. */
    apply: (update: PendingUpdate) => {
      setFailure("");
      client.applyUpdate(update, crypto.randomUUID()).then(refresh, (error: unknown) => setFailure(errorMessage(error)));
    },
    dismiss: () => setDismissedKeys((current) => new Set([...current, ...updates.map(noticeKey)])),
  };
}
