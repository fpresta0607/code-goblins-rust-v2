import { useState } from "react";
import { Icon } from "../Icon";
import type { Theme } from "../theme";
import { AccountLine } from "../ui/cards/account-line";
import { ChoiceRow, OFF_ON, type TwoChoices } from "../ui/choice-row";
import { ListGroup } from "../ui/list-group";
import { failureMessage } from "../ui/loadable";
import { NotificationsRow, type NotificationsState } from "../ui/settings/notifications-row";
import { SettingsLive } from "../ui/settings/settings-live";
import { StateLine } from "../ui/state-line";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";

const THEMES: TwoChoices<Theme> = [
  { value: "night", label: "Night" },
  { value: "light", label: "Light" },
];

/** Settings on the running engine, then what the shell itself owns: the theme, notifications, shows, What's New, Help and the way to the classic workspace. */
export function SettingsTile({ tileId }: { tileId: string }) {
  const { token, theme, setTheme, tiles, shows, showsClient, refresh, whatsNew } = useShell();
  const [notifications, setNotifications] = useState<NotificationsState>(() => ("Notification" in window ? Notification.permission : "unsupported"));
  const [showsFailure, setShowsFailure] = useState("");
  const setQuiet = (quiet: boolean) => {
    setShowsFailure("");
    showsClient.setQuiet(quiet).then(refresh, (error: unknown) => setShowsFailure(failureMessage(error)));
  };
  return (
    <TileFrame tileId={tileId} data-feature="settings" lead={<Icon name="settings" />} name="Settings">
      <SettingsLive token={token} onOpenTerminal={(sessionId) => tiles.open({ kind: "terminal", sessionId }, tileId)}>
        <ListGroup label="Display">
          <ChoiceRow icon="moon" label="Theme" choices={THEMES} value={theme} onChoose={setTheme} />
        </ListGroup>
        <ListGroup label="Alerts" data-feature="settings-notifications">
          <NotificationsRow state={notifications} onTurnOn={() => void Notification.requestPermission().then(setNotifications)} />
        </ListGroup>
        {shows && (
          <ListGroup label="Shows">
            <ChoiceRow icon="image" label="Quiet shows" choices={OFF_ON} value={shows.isQuiet} onChoose={setQuiet} />
            {showsFailure && <StateLine kind="error" text={showsFailure} />}
          </ListGroup>
        )}
        <ListGroup label="More">
          {whatsNew.note && (
            <AccountLine lead={<Icon name="sparkle" className="mx-1 size-icon-lg text-muted" />} name="What's new" detail={`Goblins ${whatsNew.note.version}`} onSelect={whatsNew.open} />
          )}
          <AccountLine lead={<Icon name="phone" className="mx-1 size-icon-lg text-muted" />} name="Phone" detail="pairing, devices" onSelect={() => tiles.open({ kind: "phone" }, tileId)} />
          <AccountLine lead={<Icon name="spark" className="mx-1 size-icon-lg text-muted" />} name="Help" detail="ways to start, keys" onSelect={() => tiles.open({ kind: "help" }, tileId)} />
          <AccountLine
            lead={<Icon name="external" className="mx-1 size-icon-lg text-muted" />}
            name="Classic workspace"
            detail="terminal, files, Git, connections, quests"
            onSelect={() => {
              window.location.hash = "#legacy";
            }}
          />
        </ListGroup>
      </SettingsLive>
    </TileFrame>
  );
}
