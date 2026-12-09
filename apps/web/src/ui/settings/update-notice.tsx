import type { PendingUpdate } from "../../settings-api";
import { AlertToast } from "../alert-toast";
import { readyUpdates, updateNotice } from "../update-rules";
import { UpdateMark } from "./update-mark";

type UpdateNoticeProps = {
  updates: readonly PendingUpdate[];
  isApplying?: boolean;
  /** Applies the one update the notice names. */
  onApply: (update: PendingUpdate) => void;
  /** Opens Settings, where several updates are listed. */
  onOpen: () => void;
  onDismiss: () => void;
};

/** The one notice for what the update checker found. */
export function UpdateNotice({ updates, isApplying = false, onApply, onOpen, onDismiss }: UpdateNoticeProps) {
  const notice = updateNotice(updates);
  if (!notice) return null;
  const ready = readyUpdates(updates);
  const only = ready.length === 1 ? ready[0] : null;
  return (
    <AlertToast
      lead={only ? <UpdateMark kind={only.kind} id={only.id} iconUrl={only.icon_url} className="size-8" /> : <UpdateMark kind="app" id="goblins" className="size-8" />}
      title={notice.title}
      detail={notice.detail}
      actionLabel={notice.actionLabel}
      isBusy={isApplying}
      onOpen={only ? () => onApply(only) : onOpen}
      onDismiss={onDismiss}
    />
  );
}
