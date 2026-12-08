import { useMemo } from "react";
import { createSettingsClient, type GoblinContext } from "../../settings-api";
import { ready } from "../loadable";
import { UsagePanel } from "./usage-panel";
import { useUsage } from "./use-usage";

type UsageLiveProps = {
  token: string;
  /** Contexts read from each chat record. They are shown while the engine does not serve the contexts route. */
  chatContexts?: readonly GoblinContext[];
  /** The goblin whose context is open. */
  openChatId?: string;
};

/** The Usage tile's body on the running engine. */
export function UsageLive({ token, chatContexts, openChatId }: UsageLiveProps) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const { usage, contexts, failure, now, onCompact, onRetryUsage, onRetryContexts } = useUsage(client);
  // A chat record carries no way to compact, so that is offered only with the route that serves it.
  const fromChats = contexts.status === "unavailable" && chatContexts !== undefined ? chatContexts : null;
  return (
    <UsagePanel
      key={openChatId ?? ""}
      usage={usage}
      contexts={fromChats ? ready(fromChats) : contexts}
      failure={failure}
      now={now}
      openChatId={openChatId}
      onCompact={fromChats ? undefined : onCompact}
      onRetryUsage={onRetryUsage}
      onRetryContexts={onRetryContexts}
    />
  );
}
