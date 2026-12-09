import { useState } from "react";
import { Icon } from "../Icon";
import type { Theme } from "../theme";
import { AccountLine } from "../ui/cards/account-line";
import { CheckOption } from "../ui/cards/check-option";
import { RadioOption } from "../ui/cards/radio-option";
import { ListGroup } from "../ui/list-group";
import { failureMessage } from "../ui/loadable";
import { NotificationsRow, type NotificationsState } from "../ui/settings/notifications-row";
import { SettingsLive } from "../ui/settings/settings-live";
import { StateLine } from "../ui/state-line";
import { DecisionModelSettings } from "./decision-model-settings";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";

const THEMES: readonly { theme: Theme; label: string }[] = [
  { theme: "night", label: "Night" },
  { theme: "light", label: "Light" },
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
      <SettingsLive token={token} onOpenTerminal={(sessionId) => tiles.open({ kind: "terminal", sessionId }, tileId)} decisionModel={<DecisionModelSettings />}>
        <ListGroup label="Theme">
          <div role="radiogroup" aria-label="Theme" className="grid gap-1">
            {THEMES.map((option) => (
              <RadioOption key={option.theme} label={option.label} isChecked={theme === option.theme} onSelect={() => setTheme(option.theme)} />
            ))}
          </div>
        </ListGroup>
        <ListGroup label="Alerts" data-feature="settings-notifications">
          <NotificationsRow state={notifications} onTurnOn={() => void Notification.requestPermission().then(setNotifications)} />
        </ListGroup>
        {shows && (
          <ListGroup label="Shows">
            <CheckOption label="Quiet shows" hint="goblin work in the CEO's chat" isChecked={shows.isQuiet} onToggle={() => setQuiet(!shows.isQuiet)} />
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
