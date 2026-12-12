import { useEffect, useRef, type HTMLAttributes } from "react";
import { Icon } from "../../Icon";
import { partsPress, type MachineRow, type MachineState, type MachineView } from "../../shell/first-run-cards";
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

const PARTS_DETAIL = "Checks each download against its pinned SHA-256 before installing";

function rowDetail(row: MachineRow): string {
  if (row.id === "browser" && row.detail) return row.detail;
  const state = row.version ? `${STATE_TEXT[row.state]}, ${row.version}` : STATE_TEXT[row.state];
  return row.detail ? `${state}: ${row.detail}` : state;
}

const STATE_TEXT: Readonly<Record<MachineState, string>> = {
  ready: "ready",
  missing: "not found",
  outdated: "out of date",
  silent: "no answer",
  optional: "optional",
};

type SetupMachineCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  machine: Loadable<MachineView>;
  isInstalling: boolean;
  isBusy: boolean;
  failure?: string;
  progress?: string;
  onInstall: () => void;
  onInstallParts: () => void;
  onRetry: () => void;
  onContinue: () => void;
};

function MachineLine({ row }: { row: MachineRow }) {
  const icon = row.state === "ready" ? "check" : row.state === "optional" ? "minus" : "warning";
  return (
    <AccountLine
      lead={<Icon name={icon} className="mx-1 size-icon-lg text-muted" />}
      name={row.name}
      detail={rowDetail(row)}
    />
  );
}

export function SetupMachineCard({
  machine,
  isInstalling,
  isBusy,
  failure,
  progress = "Installing",
  onInstall,
  onInstallParts,
  onRetry,
  onContinue,
  "data-feature": feature,
}: SetupMachineCardProps) {
  const view = machine.status === "ready" ? machine.data : null;
  const isReady = view !== null && !view.isWaiting;
  const continueRef = useRef<HTMLButtonElement>(null);
  const wasInstalling = useRef(isInstalling);
  useEffect(() => {
    if (wasInstalling.current && !isInstalling) continueRef.current?.focus();
    wasInstalling.current = isInstalling;
  }, [isInstalling]);
  return (
    <DialogueFrame data-feature={feature} className="setup-card flex w-setup max-w-full flex-col" bodyClassName="flex min-h-0 flex-col gap-3 p-4">
      <CardHeader persona="ceo" state={isInstalling ? "working" : "idle"} title="This computer" />
      <div className="-m-1 grid min-h-0 content-start gap-3 overflow-y-auto p-1">
        <Loaded state={machine} unavailable="Setup is not reported yet" onRetry={onRetry}>
          {({ rows, lit, readyCount, byHand, parts }) => (
            <>
              <BlockMeter lit={lit} label={`${readyCount} of ${lit.length} ready`} />
              {rows.length === 0 ? <StateLine kind="note" text="All ready" /> : <div className="grid">{rows.map((row) => <MachineLine key={row.id} row={row} />)}</div>}
              {parts && <AccountLine lead={<Icon name="download" className="mx-1 size-icon-lg text-muted" />} name={parts.title} detail={PARTS_DETAIL} />}
              {byHand.map((step) => (
                <AccountLine key={step.id} lead={<Icon name="wrench" className="mx-1 size-icon-lg text-muted" />} name={step.title} detail={step.by_hand} />
              ))}
            </>
          )}
        </Loaded>
      </div>
      <p role="status" className={isInstalling ? "flex min-h-control-md items-center gap-2 text-muted" : "sr-only"}>
        {isInstalling && (
          <>
            <span aria-hidden="true">
              <Pips label="installing" />
            </span>
            {progress}
          </>
        )}
      </p>
      {failure && <StateLine kind="error" text={failure} />}
      <CardFoot>
        {isReady ? (
          <Keycap ref={continueRef} disabled={isBusy} onClick={onContinue}>
            Continue
          </Keycap>
        ) : (
          <>
            <TextButton ref={continueRef} disabled={isBusy} onClick={onContinue}>
              Continue
            </TextButton>
            <span className="flex-1" />
            {view?.parts && (
              <Keycap icon="download" disabled={isBusy} onClick={onInstallParts}>
                {partsPress(view.parts)}
              </Keycap>
            )}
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
