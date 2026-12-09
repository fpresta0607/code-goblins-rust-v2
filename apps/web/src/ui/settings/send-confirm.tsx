import { Icon } from "../../Icon";
import type { ListedLine } from "../decision-model-rules";
import { ListedPhrase } from "../listed-phrase";
import { TextButton } from "../text-button";

type SendConfirmProps = {
  line: ListedLine;
  confirmLabel: string;
  isBusy: boolean;
  onConfirm: () => void;
  onCancel: () => void;
};

export function SendConfirm({ line, confirmLabel, isBusy, onConfirm, onCancel }: SendConfirmProps) {
  return (
    <div role="group" aria-label="Confirm" data-feature="settings-decision-model-confirm" className="grid gap-2 px-2 pb-2">
      <div className="flex items-start gap-2">
        <Icon name="send" className="mt-1 flex-none text-waiting" />
        <ListedPhrase phrase={line.phrase} list={line.list} />
      </div>
      <div className="flex justify-end gap-1">
        <TextButton onClick={onCancel}>Cancel</TextButton>
        <TextButton disabled={isBusy} onClick={onConfirm}>
          {confirmLabel}
        </TextButton>
      </div>
    </div>
  );
}
