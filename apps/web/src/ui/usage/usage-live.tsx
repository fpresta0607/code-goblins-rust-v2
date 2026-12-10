import { useMemo } from "react";
import { createSettingsClient, type GoblinContext } from "../../settings-api";
import type { NextSteps } from "../empty-panels";
import { ready } from "../loadable";
import { UsagePanel } from "./usage-panel";
import { useUsage } from "./use-usage";

type UsageLiveProps = {
  token: string;
  chatContexts?: readonly GoblinContext[];
  openChatId?: string;
  steps?: NextSteps;
  onBack?: () => void;
};

/** The Usage tile's body on the running engine. */
export function UsageLive({ token, chatContexts, openChatId, steps, onBack }: UsageLiveProps) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const { usage, contexts, failure, now, onCompact, onRetryUsage, onRetryContexts } = useUsage(client);
  const fromChats = contexts.status === "unavailable" && chatContexts !== undefined ? chatContexts : null;
  return (
    <UsagePanel
      key={openChatId ?? ""}
      usage={usage}
      contexts={fromChats ? ready(fromChats) : contexts}
      failure={failure}
      now={now}
      openChatId={openChatId}
      steps={steps}
      onBack={onBack}
      onCompact={fromChats ? undefined : onCompact}
      onRetryUsage={onRetryUsage}
      onRetryContexts={onRetryContexts}
    />
  );
}
