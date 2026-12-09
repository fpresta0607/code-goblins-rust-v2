import { Icon } from "../../Icon";
import { TextButton } from "../text-button";

type SendConfirmProps = {
  text: string;
  confirmLabel: string;
  isBusy: boolean;
  onConfirm: () => void;
  onCancel: () => void;
};

export function SendConfirm({ text, confirmLabel, isBusy, onConfirm, onCancel }: SendConfirmProps) {
  return (
    <div role="group" aria-label="Confirm" data-feature="settings-decision-model-confirm" className="grid gap-2 px-2 pb-2">
      <p className="flex items-start gap-2">
        <Icon name="send" className="mt-1 flex-none text-waiting" />
        <span className="min-w-0 wrap-anywhere">{text}</span>
      </p>
      <div className="flex justify-end gap-1">
        <TextButton onClick={onCancel}>Cancel</TextButton>
        <TextButton disabled={isBusy} onClick={onConfirm}>
          {confirmLabel}
        </TextButton>
      </div>
    </div>
  );
}
