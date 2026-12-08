import { useState } from "react";
import { ActionRow } from "../ui/stream/action-row";
import { TextButton } from "../ui/text-button";
import type { QueuedMessage } from "../workspace-api";
import { StatusLine } from "./status-line";

type QueuedRowProps = {
  message: QueuedMessage;
  isBusy: boolean;
  onSendNext: () => void;
  onCancel: () => void;
};

/** A message waiting for the current turn to reach a safe boundary. */
export function QueuedRow({ message, isBusy, onSendNext, onCancel }: QueuedRowProps) {
  const [isOpen, setIsOpen] = useState(false);
  return (
    <ActionRow icon="clock" verb="Queued" target={message.text} isOpen={isOpen} onToggle={() => setIsOpen((current) => !current)}>
      {message.blocked_reason && <StatusLine text={message.blocked_reason} />}
      <div className="flex gap-1">
        <TextButton disabled={isBusy} onClick={onSendNext}>
          Send next
        </TextButton>
        <TextButton disabled={isBusy} onClick={onCancel}>
          Cancel
        </TextButton>
      </div>
    </ActionRow>
  );
}
