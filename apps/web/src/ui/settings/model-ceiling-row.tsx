import { Icon } from "../../Icon";
import type { Ceiling, DecisionModel } from "../../decision-model-api";
import { AccountLine } from "../cards/account-line";
import { ceilingName, nextCeiling, priceCurrency } from "../decision-model-rules";
import { IconButton } from "../icon-button";

type ModelCeilingRowProps = { model: DecisionModel; isBusy: boolean; onSetCeiling: (ceiling: Ceiling | null) => void };

export function ModelCeilingRow({ model, isBusy, onSetCeiling }: ModelCeilingRowProps) {
  const currency = priceCurrency(model);
  const lower = nextCeiling(model.ceiling, "down", currency);
  const higher = nextCeiling(model.ceiling, "up", currency);
  return (
    <AccountLine lead={<Icon name="shield" className="mx-1 size-icon-lg text-muted" />} name={ceilingName(model.ceiling)} detail={model.ceiling ? "per million tokens" : undefined}>
      <span className="flex gap-1">
        <IconButton icon="minus" label="Lower ceiling" disabled={isBusy || lower === null} onClick={lower === null ? undefined : () => onSetCeiling(lower.ceiling)} />
        <IconButton icon="plus" label="Raise ceiling" disabled={isBusy || higher === null} onClick={higher === null ? undefined : () => onSetCeiling(higher.ceiling)} />
      </span>
    </AccountLine>
  );
}
