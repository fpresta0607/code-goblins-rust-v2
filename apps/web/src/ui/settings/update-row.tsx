import { Icon } from "../../Icon";
import type { PendingUpdate } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { Keycap } from "../keycap";
import { Pips } from "../pips";
import { TextButton } from "../text-button";
import { updateActionLabel, updateDetail, updateStateLabel } from "../update-rules";
import { UpdateMark } from "./update-mark";

type UpdateRowProps = {
  update: PendingUpdate;
  /** The only update pending: its action is the tile's one keycap. */
  isPrimary: boolean;
  isBusy?: boolean;
  onApply: () => void;
};

export function UpdateRow({ update, isPrimary, isBusy = false, onApply }: UpdateRowProps) {
  const actionLabel = updateActionLabel(update.state);
  const stateLabel = updateStateLabel(update.state);
  return (
    <AccountLine
      lead={<UpdateMark kind={update.kind} id={update.id} iconUrl={update.icon_url} />}
      name={`${update.name} ${update.installed_version}`}
      detail={updateDetail(update)}
    >
      {update.state === "applying" && <Pips label={stateLabel} />}
      {update.state === "waiting" && (
        <span role="img" aria-label={stateLabel} className="text-muted">
          <Icon name="clock" />
        </span>
      )}
      {update.state === "failed" && (
        <span role="img" aria-label={stateLabel} className="text-danger">
          <Icon name="warning" />
        </span>
      )}
      {actionLabel &&
        (isPrimary && update.state === "ready" ? (
          <Keycap icon="refresh" aria-label={`${actionLabel} ${update.name}`} disabled={isBusy} onClick={onApply}>
            {actionLabel}
          </Keycap>
        ) : (
          <TextButton aria-label={`${actionLabel} ${update.name}`} disabled={isBusy} onClick={onApply}>
            {actionLabel}
          </TextButton>
        ))}
    </AccountLine>
  );
}
