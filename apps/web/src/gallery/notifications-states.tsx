import { NotificationsRow, type NotificationsState } from "../ui/settings/notifications-row";
import { noop } from "./fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const STATES: readonly { state: NotificationsState; detail: string }[] = [
  { state: "default", detail: "notifications off" },
  { state: "granted", detail: "notifications on" },
  { state: "denied", detail: "notifications blocked" },
  { state: "unsupported", detail: "no notifications here" },
];

export function NotificationsStates() {
  return (
    <StateGrid title="Notifications">
      {STATES.map(({ state, detail }) => (
        <StateTile key={state} icon="settings" name="Settings" detail={detail}>
          <NotificationsRow state={state} onTurnOn={noop} />
        </StateTile>
      ))}
    </StateGrid>
  );
}
