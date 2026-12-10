import { useState } from "react";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { IconButton } from "../ui/icon-button";
import { Loaded } from "../ui/loaded";
import { StateLine } from "../ui/state-line";
import { PhoneAddressGroup } from "./phone-address-group";
import { PhoneDevicesGroup } from "./phone-devices-group";
import { deviceRows } from "./phone-model";
import { PhonePairingGroup } from "./phone-pairing-group";
import { PhoneTailnetGroup } from "./phone-tailnet-group";
import { useShell } from "./shell-context";
import { usePhoneSettings } from "./use-phone-settings";

/** The Phone section: pairing and the paired devices, or one press to set up when there is neither. */
export function PhoneSettings() {
  const { token } = useShell();
  const phone = usePhoneSettings(token);
  const [isSettingUp, setIsSettingUp] = useState(false);
  return (
    <div data-feature="phone" className="flex flex-1 flex-col gap-4">
      {phone.staleError && <StateLine kind="error" text={phone.staleError} onRetry={phone.refresh} />}
      <Loaded state={phone.state} unavailable="The phone is not reported yet" onRetry={phone.refresh}>
        {(report) => {
          const isUnused = report.listener.origin === null && report.devices.length === 0;
          if (isUnused && !isSettingUp) return <EmptyState {...emptyPanel("phone", { "set-up-phone": () => setIsSettingUp(true) })} />;
          return (
            <div className="grid gap-4">
              {isUnused && (
                <span>
                  <IconButton icon="back" label="Back" onClick={() => setIsSettingUp(false)} />
                </span>
              )}
              <PhoneAddressGroup listener={report.listener} isFormInitiallyOpen={isSettingUp} failure={phone.setupFailure} isBusy={phone.isBusy} onSetUp={phone.setUp} />
              <PhoneTailnetGroup listener={report.listener} />
              {report.listener.running && <PhonePairingGroup pairing={phone.pairing} failure={phone.pairFailure} isBusy={phone.isBusy} onPair={phone.pair} onHide={phone.hidePairing} />}
              <PhoneDevicesGroup rows={deviceRows(report, phone.now)} failure={phone.revokeFailure} isBusy={phone.isBusy} onRevoke={phone.revoke} />
            </div>
          );
        }}
      </Loaded>
    </div>
  );
}
