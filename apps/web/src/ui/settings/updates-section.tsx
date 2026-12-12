import type { PendingUpdate, UpdatesReport } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { CardFoot } from "../cards/card-foot";
import { CheckBox } from "../check-box";
import { Keycap } from "../keycap";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { SettingRow } from "../setting-row";
import { StateLine } from "../state-line";
import { appStatus, isAppliedElsewhere, orderUpdates, readyUpdates, updateKey } from "../update-rules";
import { settingRow } from "../settings-sections";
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
  const autoUpdate = settingRow("auto-update");
  const ready = updates.status === "ready" ? readyUpdates(updates.data.updates) : [];
  return (
    <>
      <div data-setting="version" className="grid gap-1">
        <Loaded state={updates} unavailable="Updates are not reported yet" onRetry={onRetry}>
          {(report) => {
            const ordered = orderUpdates(report.updates);
            const hasAppUpdate = ordered.some((update) => update.kind === "app");
            const applicable = ordered.filter((update) => !isAppliedElsewhere(update));
            return (
              <>
                {!hasAppUpdate && <AccountLine lead={<UpdateMark kind="app" id="goblins" />} name={`Goblins ${report.app_version}`} detail={appStatus(report, now)} />}
                {ordered.map((update) => (
                  <UpdateRow key={updateKey(update)} update={update} isPrimary={applicable.length === 1} isBusy={isBusy} onApply={() => onApply(update)} />
                ))}
                {report.unchecked?.filter((item) => item.kind !== "app").map((item) => (
                  <AccountLine
                    key={updateKey(item)}
                    lead={<UpdateMark kind={item.kind} id={item.id} />}
                    name={[item.name, item.kind === "agent" && item.part, item.installed_version].filter(Boolean).join(" ")}
                    detail={item.reason}
                  />
                ))}
                {report.current?.map((item) => (
                  <AccountLine
                    key={updateKey(item)}
                    lead={<UpdateMark kind={item.kind} id={item.id} />}
                    name={[item.name, item.kind === "agent" && item.part, item.version].filter(Boolean).join(" ")}
                    detail="up to date"
                  />
                ))}
              </>
            );
          }}
        </Loaded>
      </div>
      {isAutoUpdate.status === "ready" && (
        <SettingRow {...autoUpdate} onReset={isAutoUpdate.data ? () => onSetAutoUpdate(false) : undefined}>
          <CheckBox label={autoUpdate.name} isChecked={isAutoUpdate.data} onToggle={() => onSetAutoUpdate(!isAutoUpdate.data)} />
        </SettingRow>
      )}
      {failure && <StateLine kind="error" text={failure} />}
      {ready.length > 1 && (
        <CardFoot>
          <span className="flex-1" />
          <Keycap icon="refresh" disabled={isBusy} onClick={onApplyAll}>
            Update all
          </Keycap>
        </CardFoot>
      )}
    </>
  );
}
