import { useState } from "react";
import { ChoiceRow } from "../ui/choice-row";
import { HelpPanel } from "../ui/help/help-panel";
import { ListGroup } from "../ui/list-group";
import { noop } from "./fixtures";
import { SETTINGS_EMPTY, SETTINGS_FAILED, SETTINGS_LOADING, SETTINGS_TODAY } from "./settings-data";
import { SettingsFixture } from "./settings-fixture";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";
import { StorageFixture } from "./storage-fixture";

function AppGroup() {
  const [theme, setTheme] = useState("night");
  return (
    <ListGroup label="Display">
      <ChoiceRow
        icon="moon"
        label="Theme"
        choices={[
          { value: "night", label: "Night" },
          { value: "light", label: "Light" },
        ]}
        value={theme}
        onChoose={setTheme}
      />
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
        <HelpPanel onIdea={noop} onStart={noop} />
      </StateTile>
    </StateGrid>
  );
}
