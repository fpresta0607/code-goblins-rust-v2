import { useState } from "react";
import { Icon } from "../Icon";
import { MAX_DEVICE_LABEL, type PhonePairing } from "../phone-api";
import { Keycap } from "../ui/keycap";
import { ListGroup } from "../ui/list-group";
import { StateLine } from "../ui/state-line";
import { PhonePairingView } from "./phone-pairing-view";

type PhonePairingGroupProps = {
  pairing: PhonePairing | null;
  failure: string;
  isBusy: boolean;
  onPair: (label: string) => void;
  onHide: () => void;
};

export function PhonePairingGroup({ pairing, failure, isBusy, onPair, onHide }: PhonePairingGroupProps) {
  const [label, setLabel] = useState("Phone");
  const name = label.trim();
  const pair = () => {
    if (name !== "" && !isBusy) onPair(name);
  };
  return (
    <ListGroup label="Pairing">
      {pairing ? (
        <PhonePairingView pairing={pairing} onHide={onHide} />
      ) : (
        <div className="flex flex-wrap items-center gap-3">
          <div className="field-frame flex h-control-lg min-w-0 flex-1 items-center gap-2 rounded-control bg-sunk px-3 text-muted">
            <Icon name="edit" className="flex-none" />
            <input
              aria-label="Phone name"
              placeholder="Phone name"
              value={label}
              maxLength={MAX_DEVICE_LABEL}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setLabel(event.target.value)}
              onKeyDown={(event) => {
                if (event.key !== "Enter") return;
                event.preventDefault();
                pair();
              }}
              className="min-w-0 flex-1 text-text placeholder:text-muted"
            />
          </div>
          <Keycap icon="phone" disabled={isBusy || name === ""} onClick={pair}>
            Pair phone
          </Keycap>
        </div>
      )}
      {failure && <StateLine kind="error" text={failure} />}
    </ListGroup>
  );
}
