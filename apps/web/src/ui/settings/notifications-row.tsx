import { SettingRow } from "../setting-row";
import { TextButton } from "../text-button";
import { settingRow } from "../settings-sections";

export type NotificationsState = NotificationPermission | "unsupported";

const STATE_WORDS: Readonly<Record<Exclude<NotificationsState, "default">, string>> = {
  granted: "on",
  denied: "blocked",
  unsupported: "not available here",
};

type NotificationsRowProps = {
  state: NotificationsState;
  onTurnOn: () => void;
};

/** The browser's own permission, which only the browser can take back, so the row has no way back. */
export function NotificationsRow({ state, onTurnOn }: NotificationsRowProps) {
  return (
    <SettingRow {...settingRow("notifications")}>
      {state === "default" ? <TextButton onClick={onTurnOn}>Turn on</TextButton> : <span className="text-muted">{STATE_WORDS[state]}</span>}
    </SettingRow>
  );
}
