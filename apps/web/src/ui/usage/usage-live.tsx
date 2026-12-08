import { useMemo } from "react";
import { createSettingsClient } from "../../settings-api";
import { UsagePanel } from "./usage-panel";
import { useUsage } from "./use-usage";

/** The Usage tile's body on the running engine. */
export function UsageLive({ token }: { token: string }) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const { usage, contexts, failure, now, onCompact, onRetryUsage, onRetryContexts } = useUsage(client);
  return <UsagePanel usage={usage} contexts={contexts} failure={failure} now={now} onCompact={onCompact} onRetryUsage={onRetryUsage} onRetryContexts={onRetryContexts} />;
}
