import { HelpPanel } from "../ui/help/help-panel";
import { noop } from "./fixtures";
import { SETTINGS_EMPTY, SETTINGS_FAILED, SETTINGS_FULL, SETTINGS_LOADING, SETTINGS_TODAY } from "./settings-data";
import { SettingsFixture } from "./settings-fixture";
import { SHELL_SLOTS } from "./settings-shell-fixture";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";
import { StorageFixture } from "./storage-fixture";

export function SettingsStates() {
  return (
    <StateGrid title="Settings: the list and each section state">
      <StateTile isBare icon="settings" name="Settings" detail="the list">
        <SettingsFixture data={SETTINGS_FULL} slots={SHELL_SLOTS} />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="general">
        <SettingsFixture data={SETTINGS_FULL} initialSection="general" slots={SHELL_SLOTS} />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="no CEO">
        <SettingsFixture data={SETTINGS_EMPTY} initialSection="ceo" />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="no keys">
        <SettingsFixture data={SETTINGS_EMPTY} initialSection="keys" />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="no connectors">
        <SettingsFixture data={SETTINGS_EMPTY} initialSection="connectors" />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="no playbooks">
        <SettingsFixture data={SETTINGS_EMPTY} initialSection="playbooks" />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="loading">
        <SettingsFixture data={SETTINGS_LOADING} initialSection="agents" />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="one failed section">
        <SettingsFixture data={{ ...SETTINGS_FULL, keys: SETTINGS_FAILED.keys }} initialSection="keys" />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="not served yet">
        <SettingsFixture data={SETTINGS_TODAY} initialSection="agents" />
      </StateTile>
      <StateTile isBare icon="settings" name="Settings" detail="diagnostics">
        <SettingsFixture data={SETTINGS_FULL} initialSection="diagnostics" />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="storage">
        <StorageFixture />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="archived chat">
        <StorageFixture isArchiveOpen />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="backup">
        <StorageFixture backup="taken" />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="backing up">
        <StorageFixture backup="running" />
      </StateTile>
      <StateTile isBare icon="spark" name="Help" detail="no CEO to ask">
        <HelpPanel onIdea={noop} onStart={noop} />
      </StateTile>
    </StateGrid>
  );
}
