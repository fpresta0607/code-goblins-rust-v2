import { Fragment } from "react";
import { joinClasses } from "../join-classes";

export type Bar = { label: string; value: string; ratio: number; isMuted?: boolean };

export function BarList({ label, bars }: { label: string; bars: readonly Bar[] }) {
  return (
    <div role="img" aria-label={label} className="grid w-bars max-w-full grid-bars items-center gap-x-3 gap-y-1 text-xs text-muted">
      {bars.map((bar) => (
        <Fragment key={bar.label}>
          <span>{bar.label}</span>
          <span className="h-3 bg-tint">
            <span className={joinClasses("block h-full", bar.isMuted ? "bg-muted" : "bg-action")} style={{ width: `${bar.ratio * 100}%` }} />
          </span>
          <span>{bar.value}</span>
        </Fragment>
      ))}
    </div>
  );
}
