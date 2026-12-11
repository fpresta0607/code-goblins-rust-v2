import { Icon } from "../Icon";
import { HelpPanel } from "../ui/help/help-panel";
import { Tile } from "../ui/tile";
import { noop } from "./fixtures";
import { SETTINGS_FULL } from "./settings-data";
import { SettingsFixture } from "./settings-fixture";
import { SHELL_SLOTS } from "./settings-shell-fixture";
import { TilePairScene } from "./tile-pair-scene";

export function SettingsScene() {
  return (
    <TilePairScene
      title="Settings and Help"
      prompt="Why did Pip use Codex for that?"
      reply="The quest was classed as a build, and your routing sends builds to Codex first. You can change that in Settings."
      openIds={["ceo"]}
    >
      <Tile lead={<Icon name="settings" />} name="Settings" onNewTile={noop} onClose={noop}>
        <SettingsFixture data={SETTINGS_FULL} initialSection="agents" hasVariables slots={SHELL_SLOTS} />
      </Tile>
      <Tile lead={<Icon name="spark" />} name="Help" onNewTile={noop} onClose={noop}>
        <HelpPanel onAsk={noop} onTour={noop} onIdea={noop} onStart={noop} />
      </Tile>
    </TilePairScene>
  );
}
