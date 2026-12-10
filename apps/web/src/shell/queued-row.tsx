import { useState } from "react";
import { ActionRow } from "../ui/stream/action-row";
import { TextButton } from "../ui/text-button";
import type { QueuedMessage } from "../workspace-api";
import { StatusLine } from "./status-line";

type QueuedRowProps = {
  message: QueuedMessage;
  isBusy: boolean;
  edit: string | undefined;
  onEdit: (text: string | null) => void;
  onSave: () => void;
  onSendNext: () => void;
  onCancel: () => void;
};

/** A message waiting for the current turn to reach a safe boundary. An open
 * edit is saved only by Save, over the revision it was made from. */
export function QueuedRow({ message, isBusy, edit, onEdit, onSave, onSendNext, onCancel }: QueuedRowProps) {
  const [isOpen, setIsOpen] = useState(false);
  const isEditing = edit !== undefined;
  return (
    <ActionRow icon="clock" verb="Queued" target={message.text} isOpen={isOpen || isEditing} onToggle={() => setIsOpen((current) => !current)}>
      {message.blocked_reason && <StatusLine text={message.blocked_reason} />}
      {isEditing ? (
        <>
          <textarea
            aria-label="Queued message"
            value={edit}
            rows={2}
            onChange={(event) => onEdit(event.target.value)}
            className="field-frame block field-sizing-content max-h-portrait-hero w-full resize-none rounded-control bg-sunk px-3 py-2 text-md text-text outline-none"
          />
          <div className="flex gap-1">
            <TextButton disabled={isBusy || edit.trim() === ""} onClick={onSave}>
              Save
            </TextButton>
            <TextButton disabled={isBusy} onClick={() => onEdit(null)}>
              Leave as it was
            </TextButton>
          </div>
        </>
      ) : (
        <div className="flex flex-wrap gap-1">
          <TextButton disabled={isBusy} onClick={() => onEdit(message.text)}>
            Edit
          </TextButton>
          <TextButton disabled={isBusy} onClick={onSendNext}>
            Send next
          </TextButton>
          <TextButton disabled={isBusy} onClick={onCancel}>
            Cancel
          </TextButton>
        </div>
      )}
    </ActionRow>
  );
}
