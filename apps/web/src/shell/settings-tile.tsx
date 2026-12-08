import { Icon } from "../Icon";
import type { Theme } from "../theme";
import { RadioOption } from "../ui/cards/radio-option";
import { ResultRow } from "../ui/result-row";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";

const THEMES: readonly { theme: Theme; label: string }[] = [
  { theme: "night", label: "Night" },
  { theme: "light", label: "Light" },
];

/** Settings this shell owns today. Agents, keys, terminals, files and the rest still open in the classic workspace. */
export function SettingsTile({ tileId }: { tileId: string }) {
  const { theme, setTheme } = useShell();
  return (
    <TileFrame tileId={tileId} lead={<Icon name="settings" />} name="Settings">
      <div className="grid grid-cols-1 content-start gap-4 px-4 pt-2 pb-6">
        <div className="grid gap-1">
          <span id="settings-theme" className="text-xs text-muted">
            Theme
          </span>
          <div role="radiogroup" aria-labelledby="settings-theme" className="grid gap-1">
            {THEMES.map((option) => (
              <RadioOption key={option.theme} label={option.label} isChecked={theme === option.theme} onSelect={() => setTheme(option.theme)} />
            ))}
          </div>
        </div>
        <div className="grid gap-1">
          <span className="text-xs text-muted">Elsewhere</span>
          <ResultRow
            icon="external"
            title="Classic workspace"
            detail="Terminal, files, Git, connections, quests, agents, help"
            onClick={() => {
              window.location.hash = "#legacy";
            }}
          />
        </div>
      </div>
    </TileFrame>
  );
}
