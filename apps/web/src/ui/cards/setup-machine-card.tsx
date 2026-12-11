import type { HTMLAttributes } from "react";
import { Icon } from "../../Icon";
import type { MachineRow, MachineState, MachineView } from "../../shell/first-run-cards";
import { DialogueFrame } from "../dialogue-frame";
import { Keycap } from "../keycap";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { Pips } from "../pips";
import { StateLine } from "../state-line";
import { BlockMeter } from "../stream/block-meter";
import { TextButton } from "../text-button";
import { AccountLine } from "./account-line";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";

const STATE_TEXT: Readonly<Record<MachineState, string>> = {
  ready: "ready",
  missing: "not found",
  outdated: "out of date",
};

type SetupMachineCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  machine: Loadable<MachineView>;
  isInstalling: boolean;
  isBusy: boolean;
  failure?: string;
  onInstall: () => void;
  onRetry: () => void;
  onContinue: () => void;
};

function MachineLine({ row }: { row: MachineRow }) {
  return (
    <AccountLine lead={<Icon name="warning" className="mx-1 size-icon-lg text-muted" />} name={row.name} detail={row.version ? `${STATE_TEXT[row.state]}, ${row.version}` : STATE_TEXT[row.state]} />
  );
}

export function SetupMachineCard({ machine, isInstalling, isBusy, failure, onInstall, onRetry, onContinue, "data-feature": feature }: SetupMachineCardProps) {
  const view = machine.status === "ready" ? machine.data : null;
  const isReady = view !== null && !view.isWaiting;
  return (
    <DialogueFrame data-feature={feature} className="setup-card flex w-setup max-w-full flex-col" bodyClassName="flex min-h-0 flex-col gap-3 p-4">
      <CardHeader persona="ceo" state={isInstalling ? "working" : "idle"} title="This computer" />
      <div className="-m-1 grid min-h-0 content-start gap-3 overflow-y-auto p-1">
        <Loaded state={machine} unavailable="Setup is not reported yet" onRetry={onRetry}>
          {({ rows, lit, readyCount, byHand }) => (
            <>
              <BlockMeter lit={lit} label={`${readyCount} of ${lit.length} ready`} />
              {rows.length === 0 ? <StateLine kind="note" text="All ready" /> : <div className="grid">{rows.map((row) => <MachineLine key={row.id} row={row} />)}</div>}
              {byHand.map((step) => (
                <AccountLine key={step.id} lead={<Icon name="wrench" className="mx-1 size-icon-lg text-muted" />} name={step.title} detail={step.by_hand} />
              ))}
            </>
          )}
        </Loaded>
      </div>
      {isInstalling && (
        <p role="status" className="flex min-h-control-md items-center gap-2 text-muted">
          <Pips label="installing" />
          Installing
        </p>
      )}
      {failure && <StateLine kind="error" text={failure} />}
      <CardFoot>
        {isReady ? (
          <Keycap disabled={isBusy} onClick={onContinue}>
            Continue
          </Keycap>
        ) : (
          <>
            <TextButton disabled={isBusy} onClick={onContinue}>
              Continue
            </TextButton>
            <span className="flex-1" />
            {view?.install && (
              <Keycap icon={view.install.needs_administrator ? "shield" : "download"} disabled={isBusy} onClick={onInstall}>
                Install
              </Keycap>
            )}
          </>
        )}
      </CardFoot>
    </DialogueFrame>
  );
}
