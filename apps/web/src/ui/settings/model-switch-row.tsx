import { Icon } from "../../Icon";
import type { DecisionModel } from "../../decision-model-api";
import { STATE_WORDS } from "../decision-reasons";
import { HarnessMark } from "../harness-mark";
import { NameText } from "../name-text";
import { SettingRow } from "../setting-row";
import { settingRow } from "../settings-sections";
import { TextButton } from "../text-button";

type ModelSwitchRowProps = { model: DecisionModel; isBusy: boolean; onPress: () => void };

/** Off is the default, so an enabled model's way back is the same press that turns it off. */
export function ModelSwitchRow({ model, isBusy, onPress }: ModelSwitchRowProps) {
  const action = model.enabled ? "Turn off" : "Turn on";
  return (
    <SettingRow {...settingRow("decision-switch")} onReset={model.enabled && !isBusy ? onPress : undefined}>
      <span className="flex items-center gap-2 px-2">
        {model.provider ? <HarnessMark harness={model.provider.id} className="size-icon-md text-text" /> : <Icon name="plug" className="text-muted" />}
        <span className="grid">
          <span className="font-semibold">{STATE_WORDS[model.state]}</span>
          <span className="text-xs text-muted">{model.provider ? <NameText name={{ name: model.provider.name }} /> : "No provider"}</span>
        </span>
      </span>
      <TextButton aria-label={`${action} decision model`} disabled={isBusy || (!model.enabled && model.provider === null)} onClick={onPress}>
        {action}
      </TextButton>
    </SettingRow>
  );
}
