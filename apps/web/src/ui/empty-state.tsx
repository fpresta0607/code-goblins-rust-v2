import type { EmptyView } from "./empty-panels";
import { Goblin } from "./goblin";
import { IconButton } from "./icon-button";
import { Keycap } from "./keycap";
import { PixelHeading } from "./pixel-heading";

type EmptyStateProps = EmptyView & {
  isBusy?: boolean;
  /** Set when this panel was opened from another. */
  onBack?: () => void;
};

/** A tile or panel with nothing in it: a goblin, one large line and at most one button, in the middle. */
export function EmptyState({ persona, title, action, isBusy = false, onBack }: EmptyStateProps) {
  return (
    <div data-feature="empty-state" className="relative flex h-full flex-1 flex-col items-center justify-center gap-4 p-6 text-center">
      {onBack && (
        <span className="absolute top-2 left-2">
          <IconButton icon="back" label="Back" onClick={onBack} />
        </span>
      )}
      <Goblin persona={persona} state="idle" size="lg" />
      <PixelHeading as="h3" className="text-balance">
        {title}
      </PixelHeading>
      {action && (
        <Keycap disabled={isBusy} onClick={action.onPress}>
          {action.label}
        </Keycap>
      )}
    </div>
  );
}
