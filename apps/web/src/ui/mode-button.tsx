import { Icon, type IconName } from "../Icon";
import { MODE_WORDS, modeAccessibleName, type ComposerMode } from "./composer-mode";
import { joinClasses } from "./join-classes";

const MODE_ICONS: Readonly<Record<ComposerMode, IconName>> = { ask: "shield", away: "moon" };

type ModeButtonProps = {
  mode: ComposerMode;
  isLarge?: boolean;
  onClick: () => void;
};

export function ModeButton({ mode, isLarge = false, onClick }: ModeButtonProps) {
  return (
    <button
      type="button"
      aria-label={modeAccessibleName(mode)}
      title="Shift Tab"
      onClick={onClick}
      className={joinClasses(
        "inline-flex flex-none items-center gap-2 rounded-control font-medium transition-colors hover:bg-tint motion-reduce:transition-none",
        mode === "away" ? "text-waiting" : "text-working",
        isLarge ? "h-control-lg px-3 text-md" : "h-control-md px-2",
      )}
    >
      <Icon name={MODE_ICONS[mode]} className={isLarge ? "size-icon-lg" : undefined} />
      {MODE_WORDS[mode]}
    </button>
  );
}
