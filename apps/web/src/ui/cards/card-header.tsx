import { Goblin } from "../goblin";
import type { GoblinState } from "../goblin-art";

type CardHeaderProps = {
  persona: string;
  state?: GoblinState;
  title: string;
  meta?: string;
};

export function CardHeader({ persona, state = "idle", title, meta }: CardHeaderProps) {
  return (
    <div className="flex items-center gap-2">
      <Goblin persona={persona} state={state} size="sm" />
      <span className="min-w-0 leading-snug font-semibold wrap-anywhere">{title}</span>
      {meta && <span className="ml-auto text-xs text-muted">{meta}</span>}
    </div>
  );
}
