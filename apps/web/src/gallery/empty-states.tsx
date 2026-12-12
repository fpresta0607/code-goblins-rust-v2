import { emptyPanel, type EmptyPanelId, type NextSteps } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { CheckBox } from "../ui/check-box";
import { ScopePicker } from "../ui/scope-picker";
import { SettingRow } from "../ui/setting-row";
import { settingRow } from "../ui/settings-sections";
import { noop } from "./fixtures";
import { GallerySection } from "./gallery-section";
import { PROJECTS } from "./settings-fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const EVERY_STEP: NextSteps = {
  "new-quest": noop,
  "classic-workspace": noop,
  "add-project": noop,
  "pick-project": noop,
  "open-terminal": noop,
  "new-tab": noop,
  "open-crew": noop,
  "set-up-phone": noop,
  "set-up-ceo": noop,
  "add-variable": noop,
  "open-connections": noop,
  "find-file": noop,
  "open-change": noop,
  "open-files": noop,
  "ask-ceo": noop,
  "message-goblin": noop,
  "open-agents": noop,
};

const SHOWN: readonly EmptyPanelId[] = ["crew", "quests", "usage", "connections", "command-center", "no-file-open", "no-files", "nothing-open", "no-changes", "terminals", "pages", "phone", "projects", "project-gone", "goblin-gone", "ceo", "goblin"];

export function EmptyStates() {
  return (
    <GallerySection id="empty" title="Empty panels and setting rows">
      <StateGrid title="Setting row">
        <StateTile icon="settings" name="Setting" detail="at its default">
          <SettingRow {...settingRow("quiet-shows")}>
            <CheckBox label="Quiet shows" isChecked={false} onToggle={noop} />
          </SettingRow>
        </StateTile>
        <StateTile icon="settings" name="Setting" detail="changed">
          <SettingRow {...settingRow("quiet-shows")} onReset={noop}>
            <CheckBox label="Quiet shows" isChecked onToggle={noop} />
          </SettingRow>
        </StateTile>
        <StateTile icon="settings" name="Scope picker" detail="one project">
          <ScopePicker projects={PROJECTS} scope={{ kind: "project", project_id: PROJECTS[0].id }} onChange={noop} />
        </StateTile>
      </StateGrid>
      <StateGrid title="Empty panels">
        {SHOWN.map((id) => (
          <StateTile key={id} isBare icon="plus" name="Empty" detail={id}>
            <EmptyState {...emptyPanel(id, EVERY_STEP)} onBack={id === "quests" ? noop : undefined} />
          </StateTile>
        ))}
      </StateGrid>
    </GallerySection>
  );
}
