import type { ReactNode } from "react";
import appIcon from "../assets/roster/brand/app-icon-192.png";
import { IconButton } from "../ui/icon-button";
import { Keycap } from "../ui/keycap";
import { useShell } from "./shell-context";

type PhoneTopBarProps = {
  lead?: ReactNode;
  name: string;
  heading?: ReactNode;
  detail?: ReactNode;
  onBack?: () => void;
};

/** The phone's one bar: where you are, the Command Center with its count, and the new-tile plus. */
export function PhoneTopBar({ lead, name, heading, detail, onBack }: PhoneTopBarProps) {
  const { waitingCount, openCommandCenter, tiles } = useShell();
  return (
    <header className="flex flex-none items-center gap-2 bg-sunk p-2">
      {onBack ? <IconButton isStrong icon="back" label="Back" onClick={onBack} /> : <img src={appIcon} alt="" className="mx-1 size-8 flex-none" />}
      {lead}
      <span className="min-w-0">
        <span className="block leading-snug font-semibold">{heading ?? name}</span>
        {detail && <span className="flex items-center gap-1 text-xs text-muted">{detail}</span>}
      </span>
      <span className="flex-1" />
      {waitingCount > 0 ? (
        <Keycap icon="inbox" aria-label={`Command Center, ${waitingCount} waiting`} data-feature="command-center-button" onClick={openCommandCenter}>
          {waitingCount}
        </Keycap>
      ) : (
        <IconButton isStrong icon="inbox" data-feature="command-center-button" label="Command Center" onClick={openCommandCenter} />
      )}
      <IconButton isStrong icon="plus" data-tour-launcher="" label="New tile" onClick={() => tiles.openLauncher(null)} />
    </header>
  );
}
