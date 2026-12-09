import { Icon } from "../../Icon";
import type { DecisionModel } from "../../decision-model-api";
import { AccountLine } from "../cards/account-line";
import { STATE_WORDS } from "../decision-reasons";
import { NameText } from "../name-text";
import { TextButton } from "../text-button";

type ModelSwitchRowProps = { model: DecisionModel; isBusy: boolean; onPress: () => void };

export function ModelSwitchRow({ model, isBusy, onPress }: ModelSwitchRowProps) {
  const name = STATE_WORDS[model.state];
  const detail = model.provider ? <NameText name={{ name: model.provider.name }} /> : "No provider";
  const action = model.enabled ? "Turn off" : "Turn on";
  const button = (
    <TextButton aria-label={`${action} decision model`} disabled={isBusy || (!model.enabled && model.provider === null)} onClick={onPress}>
      {action}
    </TextButton>
  );
  return model.provider ? (
    <AccountLine harness={model.provider.id} name={name} detail={detail}>
      {button}
    </AccountLine>
  ) : (
    <AccountLine lead={<Icon name="plug" className="mx-1 size-icon-lg text-muted" />} name={name} detail={detail}>
      {button}
    </AccountLine>
  );
}
