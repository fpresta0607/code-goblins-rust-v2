import { SETTINGS_EMPTY, SETTINGS_FAILED, SETTINGS_LOADING, SETTINGS_TODAY } from "./settings-data";
import { SettingsFixture } from "./settings-fixture";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";
import { StorageFixture } from "./storage-fixture";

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
      <StateTile icon="settings" name="Settings" detail="storage">
        <StorageFixture />
      </StateTile>
    </StateGrid>
  );
}
