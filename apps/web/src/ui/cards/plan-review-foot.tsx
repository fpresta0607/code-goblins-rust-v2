import { useState } from "react";
import { PLAN_REVIEW } from "../help/help-content";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";

type PlanAction = "send" | "approve" | "decline";

type PlanReviewFootProps = {
  proposer: string;
  isBusy: boolean;
  send: { isDisabled: boolean; onSend: () => void } | null;
  onApprove: () => void;
  onDecline?: () => void;
};

export function PlanReviewFoot({ proposer, isBusy, send, onApprove, onDecline }: PlanReviewFootProps) {
  const [explained, setExplained] = useState<PlanAction | null>(null);
  const consequences: Readonly<Record<PlanAction, string>> = {
    send: PLAN_REVIEW.send(proposer),
    approve: PLAN_REVIEW.approve(proposer),
    decline: PLAN_REVIEW.decline(proposer),
  };
  const explain = (action: PlanAction) => ({
    "aria-description": consequences[action],
    onFocus: () => setExplained(action),
    onBlur: () => setExplained(null),
    onMouseEnter: () => setExplained(action),
    onMouseLeave: () => setExplained(null),
  });
  return (
    <div className="grid gap-2">
      <div data-card-actions="" className="flex flex-wrap items-center justify-end gap-2">
        {send ? (
          <Keycap icon="send" disabled={isBusy || send.isDisabled} onClick={send.onSend} {...explain("send")}>
            Send
          </Keycap>
        ) : (
          <>
            {onDecline && (
              <TextButton disabled={isBusy} onClick={onDecline} {...explain("decline")}>
                Decline
              </TextButton>
            )}
            <Keycap icon="check" disabled={isBusy} onClick={onApprove} {...explain("approve")}>
              Approve
            </Keycap>
          </>
        )}
      </div>
      <p aria-hidden="true" className="text-right text-sm text-muted">
        {consequences[explained ?? (send ? "send" : "approve")]}
      </p>
    </div>
  );
}
