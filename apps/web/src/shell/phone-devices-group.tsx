import { Fragment } from "react";
import { Icon } from "../Icon";
import { AccountLine } from "../ui/cards/account-line";
import { ListGroup } from "../ui/list-group";
import { StateLine } from "../ui/state-line";
import { TextButton } from "../ui/text-button";
import type { DeviceRow } from "./phone-model";

type PhoneDevicesGroupProps = {
  rows: readonly DeviceRow[];
  failure: { deviceId: string; message: string } | null;
  isBusy: boolean;
  onRevoke: (deviceId: string) => void;
};

export function PhoneDevicesGroup({ rows, failure, isBusy, onRevoke }: PhoneDevicesGroupProps) {
  return (
    <ListGroup label="Devices">
      {rows.length === 0 && <StateLine kind="note" text="No phones yet" />}
      {rows.map((row) => (
        <Fragment key={row.id}>
          <AccountLine lead={<Icon name="phone" className="mx-1 size-icon-lg text-muted" />} name={row.label} detail={row.detail}>
            {row.canRevoke && (
              <TextButton aria-label={`Revoke ${row.label}`} disabled={isBusy} onClick={() => onRevoke(row.id)}>
                Revoke
              </TextButton>
            )}
          </AccountLine>
          {failure?.deviceId === row.id && <StateLine kind="error" text={failure.message} />}
        </Fragment>
      ))}
    </ListGroup>
  );
}
