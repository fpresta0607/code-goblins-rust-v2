import type { PhonePairing } from "../phone-api";
import { CardFoot } from "../ui/cards/card-foot";
import { TextButton } from "../ui/text-button";
import { expiryLine, groupedCode, qrPictureAddress } from "./phone-model";

export function PhonePairingView({ pairing, onHide }: { pairing: PhonePairing; onHide: () => void }) {
  return (
    <div data-feature="phone-pairing" className="grid justify-items-start gap-3">
      <span data-picture className="block rounded-surface bg-sunk p-2 ring-1 ring-divider">
        <img src={qrPictureAddress(pairing.qr_svg)} alt="Pairing picture" draggable={false} className="block size-qr" />
      </span>
      <div className="grid gap-1">
        <p className="text-xs text-muted">Code</p>
        <p className="font-mono text-xl whitespace-nowrap">{groupedCode(pairing.code)}</p>
      </div>
      <div className="grid gap-1">
        <p className="text-xs text-muted">Address</p>
        <p className="font-mono wrap-anywhere">{pairing.address}</p>
      </div>
      <p className="text-muted">{expiryLine(pairing)}</p>
      <CardFoot>
        <TextButton onClick={onHide}>Hide code</TextButton>
      </CardFoot>
    </div>
  );
}
