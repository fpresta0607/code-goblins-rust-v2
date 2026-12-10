import { useState } from "react";
import { Icon } from "../Icon";
import type { PhoneListener } from "../phone-api";
import { AccountLine } from "../ui/cards/account-line";
import { ListGroup } from "../ui/list-group";
import { TextButton } from "../ui/text-button";
import { PhoneAddressForm } from "./phone-address-form";
import { listenerLine } from "./phone-model";

type PhoneAddressGroupProps = {
  listener: PhoneListener;
  isFormInitiallyOpen: boolean;
  failure: string;
  isBusy: boolean;
  onSetUp: (origin: string, port: number) => Promise<boolean>;
};

export function PhoneAddressGroup({ listener, isFormInitiallyOpen, failure, isBusy, onSetUp }: PhoneAddressGroupProps) {
  const [isFormOpen, setIsFormOpen] = useState(isFormInitiallyOpen);
  const line = listenerLine(listener);
  const save = (origin: string, port: number) => {
    void onSetUp(origin, port).then((isSet) => {
      if (isSet) setIsFormOpen(false);
    });
  };
  return (
    <ListGroup label="Address">
      <AccountLine lead={<Icon name="globe" className="mx-1 size-icon-lg text-muted" />} name={line.name} detail={line.detail}>
        {!isFormOpen && <TextButton onClick={() => setIsFormOpen(true)}>{listener.origin === null ? "Set address" : "Change"}</TextButton>}
      </AccountLine>
      {isFormOpen && <PhoneAddressForm listener={listener} failure={failure} isBusy={isBusy} onSave={save} onCancel={() => setIsFormOpen(false)} />}
    </ListGroup>
  );
}
