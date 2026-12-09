import { useState } from "react";
import type { DecisionModel } from "../decision-model-api";
import { grantedIds, settingsChange } from "../ui/decision-model-rules";
import { failureWithStatus, loadableFromError, ready, type Loadable } from "../ui/loadable";
import type { DecisionModelSectionProps } from "../ui/settings/decision-model-section";
import { useLoadable } from "../ui/use-loadable";
import { POLL_INTERVAL_MS } from "../use-decisions";
import { useOperationPress } from "../use-operation-press";
import { usePolled } from "../use-polled";
import { useShell } from "./shell-context";
import { useReloadWhenChanged } from "./use-reload-when-changed";

const LAST_DECISIONS = 5;

export function useDecisionModelSettings(): DecisionModelSectionProps {
  const { client, version, invalidate, wasServed, lastSettings } = useShell().decisionModel;
  const polled = usePolled(async (signal): Promise<Loadable<DecisionModel>> => {
    try {
      const settings = await client.settings(signal);
      wasServed.current = true;
      lastSettings.current = settings;
      return ready(settings);
    } catch (error) {
      const unserved = loadableFromError(error);
      if (unserved.status === "unavailable" && !wasServed.current) return unserved;
      throw new Error(failureWithStatus(error));
    }
  }, POLL_INTERVAL_MS);
  const { refresh } = polled;
  useReloadWhenChanged(String(version), refresh);
  const [written, setWritten] = useState<DecisionModel | null>(null);
  const last = polled.value?.status === "ready" ? polled.value.data : lastSettings.current;
  const read: Loadable<DecisionModel> =
    polled.error && last
      ? ready(last)
      : polled.error && (wasServed.current || polled.value === null)
        ? { status: "error", message: polled.error }
        : (polled.value ?? { status: "loading" });
  const model = written && read.status === "ready" && written.revision > read.data.revision ? ready(written) : read;
  const shown = model.status === "ready" ? model.data : null;
  const decisions = useLoadable(shown ? (signal) => client.decisions(LAST_DECISIONS, signal) : null, "decision-model-decisions");
  const operation = useOperationPress<"decision-model">();

  const write = (key: string, send: (settings: DecisionModel) => Promise<DecisionModel>) => {
    if (!shown) return;
    void operation.press({ key: `${shown.revision}:${key}`, scope: "decision-model" }, async () => {
      try {
        setWritten(await send(shown));
      } finally {
        invalidate();
      }
    });
  };

  return {
    model,
    decisions: decisions.state,
    isBusy: operation.busy !== null,
    failure: operation.failure?.message ?? null,
    staleError: read.status === "ready" ? polled.error : "",
    actions: {
      onSetEnabled: (isEnabled) => write(`enabled:${isEnabled}`, (settings) => client.change(settingsChange(settings, { enabled: isEnabled }))),
      onChooseModel: (modelId) => write(`model:${modelId ?? ""}`, (settings) => client.change(settingsChange(settings, { model_id: modelId }))),
      onSetCap: (cap) => write(`cap:${cap}`, (settings) => client.change(settingsChange(settings, { daily_cap: cap }))),
      onSetCeiling: (ceiling) => write(`ceiling:${ceiling?.per_million ?? ""}`, (settings) => client.setCeiling(settings.revision, ceiling)),
      onSetGranted: (projectId, isGranted) => write(`grant:${projectId}:${isGranted}`, (settings) => client.grant(settings.revision, grantedIds(settings, projectId, isGranted))),
      onRetry: () => {
        refresh();
        decisions.reload();
      },
    },
  };
}
