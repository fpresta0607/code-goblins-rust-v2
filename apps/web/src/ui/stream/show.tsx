import type { ReactNode } from "react";
import { Goblin } from "../goblin";

type ShowProps = {
  line: string;
  persona: string;
  goblinName: string;
  quest: string | null;
  caption: string;
  onOpenGoblin?: () => void;
  children?: ReactNode;
};

export function Show({ line, persona, goblinName, quest, caption, onOpenGoblin, children }: ShowProps) {
  const who = (
    <>
      <Goblin persona={persona} state="idle" size="sm" />
      <span className="font-semibold">{goblinName}</span>
      {quest && <span className="min-w-0 text-xs text-muted">{quest}</span>}
    </>
  );
  return (
    <article data-feature="show" aria-label={`${goblinName}: ${caption}`} className="grid max-w-measure grid-cols-1 gap-2">
      <p className="text-muted">{line}</p>
      {onOpenGoblin ? (
        <button
          type="button"
          aria-label={`Open ${goblinName}`}
          onClick={onOpenGoblin}
          className="flex w-fit max-w-full items-center gap-2 rounded-control py-1 pr-2 text-left text-sm transition-colors hover:bg-tint motion-reduce:transition-none"
        >
          {who}
        </button>
      ) : (
        <div className="flex items-center gap-2 py-1 text-sm">{who}</div>
      )}
      <div className="grid grid-cols-1 gap-2 pl-8">
        {children}
        <p className="text-sm">{caption}</p>
      </div>
    </article>
  );
}
