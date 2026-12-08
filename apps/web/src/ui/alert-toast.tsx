import { DialogueFrame } from "./dialogue-frame";
import { Goblin } from "./goblin";
import type { GoblinState } from "./goblin-art";
import { IconButton } from "./icon-button";
import { Keycap } from "./keycap";

type AlertToastProps = {
  persona: string;
  state: GoblinState;
  title: string;
  detail: string;
  onOpen: () => void;
  onDismiss: () => void;
};

export function AlertToast({ persona, state, title, detail, onOpen, onDismiss }: AlertToastProps) {
  return (
    <DialogueFrame role="status" bodyClassName="flex items-center gap-3 py-2 pr-2 pl-3">
      <Goblin persona={persona} state={state} size="md" />
      <span>
        <span className="block leading-snug font-semibold">{title}</span>
        <span className="block text-xs text-muted">{detail}</span>
      </span>
      <Keycap onClick={onOpen}>Open</Keycap>
      <IconButton icon="close" label="Dismiss" onClick={onDismiss} />
    </DialogueFrame>
  );
}
