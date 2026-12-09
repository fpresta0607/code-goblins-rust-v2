import { Icon } from "../../Icon";
import type { DecisionModel } from "../../decision-model-api";
import { AccountLine } from "../cards/account-line";
import { callsDetail, callsName, nextCap } from "../decision-model-rules";
import { IconButton } from "../icon-button";

type ModelCapRowProps = { model: DecisionModel; isBusy: boolean; timeZone?: string; onSetCap: (cap: number) => void };

export function ModelCapRow({ model, isBusy, timeZone, onSetCap }: ModelCapRowProps) {
  const lower = nextCap(model.daily_cap, "down");
  const higher = nextCap(model.daily_cap, "up");
  return (
    <AccountLine lead={<Icon name="gauge" className="mx-1 size-icon-lg text-muted" />} name={callsName(model)} detail={callsDetail(model, timeZone)}>
      <span className="flex gap-1">
        <IconButton icon="minus" label="Lower cap" disabled={isBusy || lower === null} onClick={lower === null ? undefined : () => onSetCap(lower)} />
        <IconButton icon="plus" label="Raise cap" disabled={isBusy || higher === null} onClick={higher === null ? undefined : () => onSetCap(higher)} />
      </span>
    </AccountLine>
  );
}
