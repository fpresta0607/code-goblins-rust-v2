import { Icon } from "../Icon";
import { Loaded } from "../ui/loaded";
import { PanelBody } from "../ui/panel-body";
import { StateLine } from "../ui/state-line";
import { PhoneAddressGroup } from "./phone-address-group";
import { PhoneDevicesGroup } from "./phone-devices-group";
import { deviceRows } from "./phone-model";
import { PhonePairingGroup } from "./phone-pairing-group";
import { PhoneTailnetGroup } from "./phone-tailnet-group";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { usePhoneSettings } from "./use-phone-settings";

export function PhoneTile({ tileId }: { tileId: string }) {
  const { token } = useShell();
  const phone = usePhoneSettings(token);
  return (
    <TileFrame tileId={tileId} data-feature="phone" lead={<Icon name="phone" />} name="Phone">
      <PanelBody>
        {phone.staleError && <StateLine kind="error" text={phone.staleError} onRetry={phone.refresh} />}
        <Loaded state={phone.state} unavailable="The phone is not reported yet" onRetry={phone.refresh}>
          {(report) => (
            <>
              <PhoneAddressGroup listener={report.listener} failure={phone.setupFailure} isBusy={phone.isBusy} onSetUp={phone.setUp} />
              <PhoneTailnetGroup listener={report.listener} />
              {report.listener.running && (
                <PhonePairingGroup pairing={phone.pairing} failure={phone.pairFailure} isBusy={phone.isBusy} onPair={phone.pair} onHide={phone.hidePairing} />
              )}
              <PhoneDevicesGroup rows={deviceRows(report, phone.now)} failure={phone.revokeFailure} isBusy={phone.isBusy} onRevoke={phone.revoke} />
            </>
          )}
        </Loaded>
      </PanelBody>
    </TileFrame>
  );
}
