import { useState } from "react";
import { RadioOption } from "../ui/cards/radio-option";
import { HelpPanel } from "../ui/help/help-panel";
import { ListGroup } from "../ui/list-group";
import { noop } from "./fixtures";
import { SETTINGS_EMPTY, SETTINGS_FAILED, SETTINGS_LOADING, SETTINGS_TODAY } from "./settings-data";
import { SettingsFixture } from "./settings-fixture";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";
import { StorageFixture } from "./storage-fixture";

/** A group the application adds under the engine's own. It is there before the engine has answered. */
function AppGroup() {
  const [theme, setTheme] = useState("Night");
  return (
    <ListGroup label="Theme">
      <div role="radiogroup" aria-label="Theme" className="grid gap-1">
        {["Night", "Light"].map((label) => (
          <RadioOption key={label} label={label} isChecked={theme === label} onSelect={() => setTheme(label)} />
        ))}
      </div>
    </ListGroup>
  );
}

export function SettingsStates() {
  return (
    <StateGrid title="Settings: the whole list in each state">
      <StateTile isBare icon="settings" name="Settings" detail="empty">
        <SettingsFixture data={SETTINGS_EMPTY} />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="loading">
        <SettingsFixture data={SETTINGS_LOADING} />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="error">
        <SettingsFixture data={SETTINGS_FAILED} />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="not served yet">
        <SettingsFixture data={SETTINGS_TODAY} />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="an app group, engine failed">
        <SettingsFixture data={SETTINGS_FAILED}>
          <AppGroup />
        </SettingsFixture>
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="storage">
        <StorageFixture />
      </StateTile>
      <StateTile isBare icon="spark" name="Help" detail="no CEO to ask">
        <HelpPanel onStart={noop} />
      </StateTile>
    </StateGrid>
  );
}
