import { useId, type ReactNode } from "react";

/** One labelled group of rows in a tile's list. A group, not a landmark: a tile holds many. */
export function ListGroup({ label, children }: { label: string; children: ReactNode }) {
  const headingId = useId();
  return (
    <div role="group" aria-labelledby={headingId} className="grid gap-1">
      <h3 id={headingId} className="pb-1 text-xs text-muted">
        {label}
      </h3>
      {children}
    </div>
  );
}
