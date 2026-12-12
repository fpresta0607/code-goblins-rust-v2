import type { EmptyView } from "./empty-panels";
import { Goblin } from "./goblin";
import { IconButton } from "./icon-button";
import { Keycap } from "./keycap";
import { PixelHeading } from "./pixel-heading";
import { TextButton } from "./text-button";

type EmptyStateProps = EmptyView & {
  isBusy?: boolean;
  isSecondary?: boolean;
  onBack?: () => void;
};

export function EmptyState({ persona, title, action, isBusy = false, isSecondary = false, onBack }: EmptyStateProps) {
  const Action = isSecondary ? TextButton : Keycap;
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
        <Action disabled={isBusy} onClick={action.onPress}>
          {action.label}
        </Action>
      )}
    </div>
  );
}
