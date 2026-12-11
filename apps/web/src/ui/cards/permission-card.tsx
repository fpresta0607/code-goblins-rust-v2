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
  /** Exactly what will run, or null when the request changes files. */
  command: string | null;
  changes?: ReactNode;
  facts: readonly CardFact[];
  pager?: { position: number; total: number; onPositionChange: (position: number) => void };
  isBusy?: boolean;
  onCopy?: () => void;
  onDecline: () => void;
  onAllowInChat?: () => void;
  onAllowOnce?: () => void;
};

/** An agent asks before it runs a command or changes a file; it then does it itself. */
export function PermissionCard({ persona, asker, command, changes, facts, pager, isBusy = false, onCopy, onDecline, onAllowInChat, onAllowOnce, "data-feature": feature }: PermissionCardProps) {
  return (
    <DialogueFrame data-feature={feature}>
      <CardHeader persona={persona} state="waiting" title={asker} />
      {command !== null && (
        <div className="flex items-start gap-2 rounded-control bg-sunk py-1 pr-1 pl-3 font-mono text-xs leading-relaxed">
          <span className="min-w-0 flex-1 py-1 whitespace-pre-wrap wrap-anywhere">{command}</span>
          {onCopy && <IconButton icon="copy" label="Copy" onClick={onCopy} />}
        </div>
      )}
      {changes}
      <FactList facts={facts} />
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
