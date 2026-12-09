import type { ReactNode } from "react";
import { Goblin } from "../goblin";

type ShowProps = {
  label: string;
  line: string | null;
  persona: string;
  goblinName: string;
  quest: string | null;
  caption: string | null;
  onOpenGoblin?: () => void;
  onExplain?: () => void;
  children?: ReactNode;
};

export function Show({ label, line, persona, goblinName, quest, caption, onOpenGoblin, onExplain, children }: ShowProps) {
  const who = (
    <>
      <Goblin persona={persona} state="idle" size="sm" />
      <span className="font-semibold">{goblinName}</span>
      {quest && <span className="min-w-0 text-xs text-muted">{quest}</span>}
    </>
  );
  return (
    <article data-feature="show" aria-label={label} className="grid max-w-measure grid-cols-1 gap-2">
      {line && <p className="max-w-measure">{line}</p>}
      <div className="flex flex-wrap items-center gap-2 text-sm">
        {onOpenGoblin ? (
          <button
            type="button"
            aria-label={`Open ${goblinName}`}
            onClick={onOpenGoblin}
            className="flex max-w-full items-center gap-2 rounded-control py-1 pr-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none"
          >
            {who}
          </button>
        ) : (
          <div className="flex items-center gap-2 py-1">{who}</div>
        )}
        {onExplain && (
          <button type="button" onClick={onExplain} className="ml-auto rounded-control px-2 py-1 text-xs text-muted transition-colors hover:bg-tint hover:text-text motion-reduce:transition-none">
            Explain this
          </button>
        )}
      </div>
      <div className="grid grid-cols-1 gap-2 pl-8">
        {children}
        {caption && <p className="text-sm">{caption}</p>}
      </div>
    </article>
  );
}
