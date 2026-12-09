import type { PendingUpdate, UpdatesReport } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { CardFoot } from "../cards/card-foot";
import { CheckOption } from "../cards/check-option";
import { Keycap } from "../keycap";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { appStatus, orderUpdates, readyUpdates } from "../update-rules";
import { UpdateMark } from "./update-mark";
import { UpdateRow } from "./update-row";

type UpdatesSectionProps = {
  updates: Loadable<UpdatesReport>;
  isAutoUpdate: Loadable<boolean>;
  failure?: string;
  isBusy?: boolean;
  now: number;
  onApply: (update: PendingUpdate) => void;
  onApplyAll: () => void;
  onSetAutoUpdate: (isAutomatic: boolean) => void;
  onRetry: () => void;
};

/** The app and every pending update of what Goblins installed. One pending update carries the
    tile's keycap on its own row; several share one keycap that applies them all. */
export function UpdatesSection({ updates, isAutoUpdate, failure, isBusy = false, now, onApply, onApplyAll, onSetAutoUpdate, onRetry }: UpdatesSectionProps) {
  return (
    <ListGroup label="Updates">
      <Loaded state={updates} unavailable="Updates are not reported yet" onRetry={onRetry}>
        {(report) => {
          const ordered = orderUpdates(report.updates);
          const hasAppUpdate = ordered.some((update) => update.kind === "app");
          return (
            <>
              {!hasAppUpdate && <AccountLine lead={<UpdateMark kind="app" id="goblins" />} name={`Goblins ${report.app_version}`} detail={appStatus(report, now)} />}
              {ordered.map((update) => (
                <UpdateRow key={`${update.kind}-${update.id}`} update={update} isPrimary={ordered.length === 1} isBusy={isBusy} onApply={() => onApply(update)} />
              ))}
            </>
          );
        }}
      </Loaded>
      {isAutoUpdate.status === "ready" && (
        <CheckOption label="Auto update" hint="agents and connectors, when idle" isChecked={isAutoUpdate.data} onToggle={() => onSetAutoUpdate(!isAutoUpdate.data)} />
      )}
      {failure && <StateLine kind="error" text={failure} />}
      {updates.status === "ready" && readyUpdates(updates.data.updates).length > 1 && (
        <CardFoot>
          <span className="flex-1" />
          <Keycap icon="refresh" disabled={isBusy} onClick={onApplyAll}>
            Update all
          </Keycap>
        </CardFoot>
      )}
    </ListGroup>
  );
}
