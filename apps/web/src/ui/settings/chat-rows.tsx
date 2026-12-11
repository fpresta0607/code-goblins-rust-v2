import { DEFAULT_COMPOSER_PREFERENCES, type ComposerPreferences, type FollowUp, type SendKey } from "../../composer-preferences";
import { nearTextZoom, textZoomName, type TextZoom } from "../../text-zoom";
import { RadioOption } from "../cards/radio-option";
import { IconButton } from "../icon-button";
import { SettingRow } from "../setting-row";
import { settingRow } from "../settings-sections";

const SEND_KEYS: readonly { value: SendKey; label: string }[] = [
  { value: "enter", label: "Enter" },
  { value: "ctrl-enter", label: "Ctrl Enter" },
];

const FOLLOW_UPS: readonly { value: FollowUp; label: string }[] = [
  { value: "queue", label: "Queue" },
  { value: "now", label: "Send now" },
];

type ChatRowsProps = {
  preferences: ComposerPreferences;
  onPreferencesChange: (preferences: ComposerPreferences) => void;
  textZoom: TextZoom;
  onTextZoomChange: (zoom: TextZoom) => void;
};

export function ChatRows({ preferences, onPreferencesChange, textZoom, onTextZoomChange }: ChatRowsProps) {
  const sendRow = settingRow("send-key");
  const followRow = settingRow("follow-up");
  const sizeRow = settingRow("text-size");
  const smaller = nearTextZoom(textZoom, -1);
  const larger = nearTextZoom(textZoom, 1);
  const choose = (change: Partial<ComposerPreferences>) => onPreferencesChange({ ...preferences, ...change });
  return (
    <>
      <SettingRow {...sendRow} onReset={preferences.sendKey === DEFAULT_COMPOSER_PREFERENCES.sendKey ? undefined : () => choose({ sendKey: DEFAULT_COMPOSER_PREFERENCES.sendKey })}>
        <div role="radiogroup" aria-label={sendRow.name} className="flex gap-1">
          {SEND_KEYS.map((option) => (
            <RadioOption key={option.value} label={option.label} isChecked={preferences.sendKey === option.value} onSelect={() => choose({ sendKey: option.value })} />
          ))}
        </div>
      </SettingRow>
      <SettingRow {...followRow} onReset={preferences.followUp === DEFAULT_COMPOSER_PREFERENCES.followUp ? undefined : () => choose({ followUp: DEFAULT_COMPOSER_PREFERENCES.followUp })}>
        <div role="radiogroup" aria-label={followRow.name} className="flex gap-1">
          {FOLLOW_UPS.map((option) => (
            <RadioOption key={option.value} label={option.label} isChecked={preferences.followUp === option.value} onSelect={() => choose({ followUp: option.value })} />
          ))}
        </div>
      </SettingRow>
      <SettingRow {...sizeRow} onReset={textZoom === 0 ? undefined : () => onTextZoomChange(0)}>
        <IconButton icon="minus" label="Smaller text" aria-disabled={smaller === null} onClick={smaller === null ? undefined : () => onTextZoomChange(smaller)} />
        <span className="w-16 text-center font-semibold whitespace-nowrap">{textZoomName(textZoom)}</span>
        <IconButton icon="plus" label="Larger text" aria-disabled={larger === null} onClick={larger === null ? undefined : () => onTextZoomChange(larger)} />
      </SettingRow>
    </>
  );
}
