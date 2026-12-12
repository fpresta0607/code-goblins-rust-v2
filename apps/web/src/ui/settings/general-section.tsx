import type { ReactNode } from "react";
import type { Theme } from "../../theme";
import { RadioOption } from "../cards/radio-option";
import { CheckBox } from "../check-box";
import { SettingRow } from "../setting-row";
import { StateLine } from "../state-line";
import { settingRow } from "../settings-sections";

const THEMES: readonly { theme: Theme; label: string }[] = [
  { theme: "night", label: "Night" },
  { theme: "light", label: "Light" },
];

export const DEFAULT_THEME: Theme = "night";

type GeneralSectionProps = {
  theme: Theme;
  onThemeChange: (theme: Theme) => void;
  isQuiet: boolean | null;
  failure?: string;
  onQuietChange: (isQuiet: boolean) => void;
  children?: ReactNode;
};

export function GeneralSection({ theme, onThemeChange, isQuiet, failure, onQuietChange, children }: GeneralSectionProps) {
  const themeRow = settingRow("theme");
  const quietRow = settingRow("quiet-shows");
  return (
    <div className="grid gap-1">
      <SettingRow {...themeRow} onReset={theme === DEFAULT_THEME ? undefined : () => onThemeChange(DEFAULT_THEME)}>
        <div role="radiogroup" aria-label={themeRow.name} className="flex gap-1">
          {THEMES.map((option) => (
            <RadioOption key={option.theme} label={option.label} isChecked={theme === option.theme} onSelect={() => onThemeChange(option.theme)} />
          ))}
        </div>
      </SettingRow>
      {isQuiet !== null && (
        <SettingRow {...quietRow} onReset={isQuiet ? () => onQuietChange(false) : undefined}>
          <CheckBox label={quietRow.name} isChecked={isQuiet} onToggle={() => onQuietChange(!isQuiet)} />
        </SettingRow>
      )}
      {children}
      {failure && <StateLine kind="error" text={failure} />}
    </div>
  );
}
