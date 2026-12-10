import type { DecisionModel } from "../../decision-model-api";
import { callsDetail, callsName, DEFAULT_DAILY_CAP, nextCap } from "../decision-model-rules";
import { IconButton } from "../icon-button";
import { SettingRow } from "../setting-row";
import { settingRow } from "../settings-sections";

type ModelCapRowProps = { model: DecisionModel; isBusy: boolean; timeZone?: string; onSetCap: (cap: number) => void };

export function ModelCapRow({ model, isBusy, timeZone, onSetCap }: ModelCapRowProps) {
  const lower = nextCap(model.daily_cap, "down");
  const higher = nextCap(model.daily_cap, "up");
  return (
    <SettingRow {...settingRow("decision-cap")} onReset={model.daily_cap === DEFAULT_DAILY_CAP || isBusy ? undefined : () => onSetCap(DEFAULT_DAILY_CAP)}>
      <IconButton icon="minus" label="Lower cap" disabled={isBusy || lower === null} onClick={lower === null ? undefined : () => onSetCap(lower)} />
      <span className="grid min-w-0 text-right">
        <span className="font-semibold">{callsName(model)}</span>
        <span className="text-xs text-muted">{callsDetail(model, timeZone)}</span>
      </span>
      <IconButton icon="plus" label="Raise cap" disabled={isBusy || higher === null} onClick={higher === null ? undefined : () => onSetCap(higher)} />
    </SettingRow>
  );
}
