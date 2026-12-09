import { Icon } from "../../Icon";
import { AccountLine } from "../cards/account-line";
import { TextButton } from "../text-button";

export type NotificationsState = NotificationPermission | "unsupported";

const DETAIL: Readonly<Record<NotificationsState, string>> = {
  granted: "on",
  default: "off",
  denied: "blocked",
  unsupported: "not available here",
};

type NotificationsRowProps = {
  state: NotificationsState;
  onTurnOn: () => void;
};

export function NotificationsRow({ state, onTurnOn }: NotificationsRowProps) {
  return (
    <AccountLine lead={<Icon name="bell" className="mx-1 size-icon-lg text-muted" />} name="Notifications" detail={DETAIL[state]}>
      {state === "default" && <TextButton onClick={onTurnOn}>Turn on</TextButton>}
    </AccountLine>
  );
}
