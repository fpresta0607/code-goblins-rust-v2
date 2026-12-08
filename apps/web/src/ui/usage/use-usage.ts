import { useState } from "react";
import type { GoblinContext, SettingsClient, UsageReport } from "../../settings-api";
import { monthOf } from "../figure-format";
import { failureMessage, type Loadable } from "../loadable";
import { useLoadable } from "../use-loadable";

type LiveUsage = {
  usage: Loadable<UsageReport>;
  contexts: Loadable<readonly GoblinContext[]>;
  failure?: string;
  now: number;
  /** The month the figures are for, as YYYY-MM. */
  month: string;
  onCompact: (chatId: string) => void;
  onRetryUsage: () => void;
  onRetryContexts: () => void;
};

/** This month's usage from the running engine. Figures the engine does not serve yet stay "unavailable". */
export function useUsage(client: SettingsClient): LiveUsage {
  const [now] = useState(() => Date.now());
  const [failure, setFailure] = useState<string>();
  const month = monthOf(now);
  const usage = useLoadable((signal) => client.usage(month, signal), `usage:${month}`);
  const contexts = useLoadable(client.goblinContexts, "contexts");
  return {
    usage: usage.state,
    contexts: contexts.state,
    failure,
    now,
    month,
    onCompact: (chatId) => {
      setFailure(undefined);
      client.compactContext(chatId, crypto.randomUUID()).then(contexts.reload, (error: unknown) => setFailure(failureMessage(error)));
    },
    onRetryUsage: usage.reload,
    onRetryContexts: contexts.reload,
  };
}
