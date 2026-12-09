import type { Ceiling, Decision, DecisionModel, DecisionModelClient } from "../../decision-model-api";
import { useOperationPress } from "../../use-operation-press";
import { grantedIds, settingsChange } from "../decision-model-rules";
import type { Loadable } from "../loadable";
import { useLoadable } from "../use-loadable";

export const LAST_DECISIONS = 5;

export type DecisionModelActions = {
  onSetEnabled: (isEnabled: boolean) => void;
  onChooseModel: (modelId: string | null) => void;
  onSetCap: (cap: number) => void;
  onSetCeiling: (ceiling: Ceiling | null) => void;
  onSetGranted: (projectId: string, isGranted: boolean) => void;
  onRetry: () => void;
};

export type DecisionModelState = {
  model: Loadable<DecisionModel>;
  decisions: Loadable<readonly Decision[]>;
  isBusy: boolean;
  failure: string | null;
  actions: DecisionModelActions;
};

export function useDecisionModel(client: DecisionModelClient): DecisionModelState {
  const settings = useLoadable(client.settings, "decision-model");
  const shown = settings.state.status === "ready" ? settings.state.data : null;
  const decisions = useLoadable(shown ? (signal) => client.decisions(LAST_DECISIONS, signal) : null, "decision-model-decisions");
  const operation = useOperationPress<"decision-model">();
  const { replace, reload } = settings;

  const write = (key: string, send: (model: DecisionModel) => Promise<DecisionModel>) => {
    if (!shown) return;
    void operation.press({ key: `${shown.revision}:${key}`, scope: "decision-model" }, async () => {
      try {
        replace(await send(shown));
      } catch (error) {
        reload();
        throw error;
      }
    });
  };

  return {
    model: settings.state,
    decisions: decisions.state,
    isBusy: operation.busy !== null,
    failure: operation.failure?.message ?? null,
    actions: {
      onSetEnabled: (isEnabled) => write(`enabled:${isEnabled}`, (model) => client.change(settingsChange(model, { enabled: isEnabled }))),
      onChooseModel: (modelId) => write(`model:${modelId ?? ""}`, (model) => client.change(settingsChange(model, { model_id: modelId }))),
      onSetCap: (cap) => write(`cap:${cap}`, (model) => client.change(settingsChange(model, { daily_cap: cap }))),
      onSetCeiling: (ceiling) => write(`ceiling:${ceiling?.per_million ?? ""}`, (model) => client.setCeiling(model.revision, ceiling)),
      onSetGranted: (projectId, isGranted) => write(`grant:${projectId}:${isGranted}`, (model) => client.grant(model.revision, grantedIds(model, projectId, isGranted))),
      onRetry: () => {
        reload();
        decisions.reload();
      },
    },
  };
}
