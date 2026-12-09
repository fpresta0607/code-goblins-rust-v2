import { Fragment, type ReactNode } from "react";
import { joinClasses } from "../join-classes";

export type Bar = { label: string; value: string; ratio: number; isMuted?: boolean; isFull?: boolean; lead?: ReactNode };

export function BarList({ label, bars, isWide = false }: { label: string; bars: readonly Bar[]; isWide?: boolean }) {
  return (
    <div
      role="img"
      aria-label={label}
      className={joinClasses("grid grid-bars items-center gap-x-3 gap-y-1 text-muted", isWide ? "w-full text-sm" : "w-bars max-w-full text-xs")}
    >
      {bars.map((bar, index) => (
        <Fragment key={`${bar.label}-${index}`}>
          <span className={isWide ? "flex items-center gap-2 text-text" : undefined}>
            {bar.lead}
            {bar.label}
          </span>
          <span className="h-3 bg-tint">
            <span
              className={joinClasses("block h-full", bar.isMuted ? "bg-muted" : bar.isFull ? "bg-waiting" : "bg-action")}
              style={{ width: `${bar.ratio * 100}%` }}
            />
          </span>
          <span>{bar.value}</span>
        </Fragment>
      ))}
    </div>
  );
}
