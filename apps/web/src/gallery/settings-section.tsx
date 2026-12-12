import { AccountsStates } from "./accounts-states";
import { DecisionModelStates } from "./decision-model-states";
import { EnvironmentStates } from "./environment-states";
import { GallerySection } from "./gallery-section";
import { LiveStates } from "./live-states";
import { NotificationsStates } from "./notifications-states";
import { SettingsScene } from "./settings-scene";
import { SettingsStates } from "./settings-states";
import { SpendScene } from "./spend-scene";
import { UpdatesStates } from "./updates-states";
import { UsageScene } from "./usage-scene";
import { UsageStates } from "./usage-states";
import { WhatsNewStates } from "./whats-new-states";

export function SettingsSection() {
  return (
    <GallerySection id="settings" title="Settings, usage and help">
      <SettingsScene />
      <UsageScene />
      <SpendScene />
      <SettingsStates />
      <UpdatesStates />
      <NotificationsStates />
      <WhatsNewStates />
      <AccountsStates />
      <DecisionModelStates />
      <EnvironmentStates />
      <UsageStates />
      <LiveStates />
    </GallerySection>
  );
}
