import type { HTMLAttributes, ReactNode } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { CardPager } from "./card-pager";
import { FactList, type CardFact } from "./fact-list";

type PermissionCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  persona: string;
  asker: string;
  command: string | null;
  rawInput: string | null;
  changes?: ReactNode;
  facts: readonly CardFact[];
  pager?: { position: number; total: number; onPositionChange: (position: number) => void };
  isBusy?: boolean;
  onCopy?: () => void;
  onDecline: () => void;
  onAllowInChat?: () => void;
  onAllowOnce?: () => void;
};

export function PermissionCard({ persona, asker, command, rawInput, changes, facts, pager, isBusy = false, onCopy, onDecline, onAllowInChat, onAllowOnce, "data-feature": feature }: PermissionCardProps) {
  return (
    <DialogueFrame data-feature={feature}>
      <CardHeader persona={persona} state="waiting" title={asker} />
      {command !== null && (
        <div className="flex items-start gap-2 rounded-control bg-sunk py-1 pr-1 pl-3 font-mono text-xs leading-relaxed">
          <bdi dir="ltr" className="min-w-0 flex-1 py-1 whitespace-pre-wrap wrap-anywhere">{command}</bdi>
          {onCopy && <IconButton icon="copy" label="Copy" onClick={onCopy} />}
        </div>
      )}
      {changes}
      <FactList facts={facts} />
      {rawInput !== null && (
        <div className="grid min-w-0 gap-1 text-xs">
          <span className="text-muted">Input</span>
          <bdi dir="ltr" className="min-w-0 rounded-control bg-sunk px-3 py-2 font-mono leading-relaxed whitespace-break-spaces wrap-anywhere">{rawInput}</bdi>
        </div>
      )}
      <CardFoot>
        {pager && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <TextButton disabled={isBusy} onClick={onDecline}>
          Decline
        </TextButton>
        <span className="flex-1" />
        {onAllowInChat && (
          <TextButton disabled={isBusy} onClick={onAllowInChat}>
            Allow in this chat
          </TextButton>
        )}
        <Keycap icon="check" disabled={isBusy || !onAllowOnce} onClick={onAllowOnce}>
          Allow once
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
