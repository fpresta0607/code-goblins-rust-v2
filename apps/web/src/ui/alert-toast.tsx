import type { ReactNode } from "react";
import { DialogueFrame } from "./dialogue-frame";
import { Goblin } from "./goblin";
import type { GoblinState } from "./goblin-art";
import { IconButton } from "./icon-button";
import { Keycap } from "./keycap";

type AlertToastProps = {
  title: string;
  detail: string;
  actionLabel?: string;
  isBusy?: boolean;
  onOpen: () => void;
  onDismiss: () => void;
} & ({ persona: string; state: GoblinState; lead?: never } | { lead: ReactNode; persona?: never; state?: never });

export function AlertToast({ persona, state, lead, title, detail, actionLabel = "Open", isBusy = false, onOpen, onDismiss }: AlertToastProps) {
  return (
    <DialogueFrame role="status" bodyClassName="flex items-center gap-3 py-2 pr-2 pl-3">
      {persona === undefined ? lead : <Goblin persona={persona} state={state} size="md" />}
      <span>
        <span className="block leading-snug font-semibold">{title}</span>
        <span className="block text-xs text-muted">{detail}</span>
      </span>
      <Keycap disabled={isBusy} onClick={onOpen}>
        {actionLabel}
      </Keycap>
      <IconButton icon="close" label="Dismiss" onClick={onDismiss} />
    </DialogueFrame>
  );
}
