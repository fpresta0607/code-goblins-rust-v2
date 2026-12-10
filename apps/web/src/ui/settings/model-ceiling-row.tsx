import type { Ceiling, DecisionModel } from "../../decision-model-api";
import { ceilingName, nextCeiling, priceCurrency } from "../decision-model-rules";
import { IconButton } from "../icon-button";
import { SettingRow } from "../setting-row";
import { settingRow } from "../settings-sections";

type ModelCeilingRowProps = { model: DecisionModel; isBusy: boolean; onSetCeiling: (ceiling: Ceiling | null) => void };

/** No ceiling is the default. */
export function ModelCeilingRow({ model, isBusy, onSetCeiling }: ModelCeilingRowProps) {
  const currency = priceCurrency(model);
  const lower = nextCeiling(model.ceiling, "down", currency);
  const higher = nextCeiling(model.ceiling, "up", currency);
  return (
    <SettingRow {...settingRow("decision-ceiling")} onReset={model.ceiling === null || isBusy ? undefined : () => onSetCeiling(null)}>
      <IconButton icon="minus" label="Lower ceiling" disabled={isBusy || lower === null} onClick={lower === null ? undefined : () => onSetCeiling(lower.ceiling)} />
      <span className="font-semibold whitespace-nowrap">{ceilingName(model.ceiling)}</span>
      <IconButton icon="plus" label="Raise ceiling" disabled={isBusy || higher === null} onClick={higher === null ? undefined : () => onSetCeiling(higher.ceiling)} />
    </SettingRow>
  );
}
