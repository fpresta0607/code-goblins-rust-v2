import { Icon, type IconName } from "../Icon";
import { MODE_WORDS, modeAccessibleName, type ComposerMode } from "./composer-mode";
import { joinClasses } from "./join-classes";

const MODE_ICONS: Readonly<Record<ComposerMode, IconName>> = { checking: "shield", ask: "shield", away: "moon", saving: "moon", unreadable: "warning", unknown: "question" };
const MODE_TONES: Readonly<Record<ComposerMode, string>> = {
  checking: "text-muted",
  ask: "text-working",
  away: "text-waiting",
  saving: "text-muted",
  unreadable: "text-danger",
  unknown: "text-muted",
};

type ModeButtonProps = {
  mode: ComposerMode;
  isLarge?: boolean;
  onClick?: () => void;
};

export function ModeButton({ mode, isLarge = false, onClick }: ModeButtonProps) {
  return (
    <button
      type="button"
      aria-label={modeAccessibleName(mode)}
      title="Shift Tab"
      disabled={!onClick}
      onClick={onClick}
      className={joinClasses(
        "inline-flex min-w-0 items-center gap-2 rounded-control text-left leading-tight font-medium transition-colors hover:bg-tint disabled:cursor-not-allowed disabled:hover:bg-transparent motion-reduce:transition-none",
        MODE_TONES[mode],
        isLarge ? "h-control-lg px-3 text-md" : "h-control-md px-2",
      )}
    >
      <Icon name={MODE_ICONS[mode]} className={isLarge ? "size-icon-lg flex-none" : "flex-none"} />
      {MODE_WORDS[mode]}
    </button>
  );
}
