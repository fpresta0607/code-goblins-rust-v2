import { useId, type ReactNode } from "react";

/** One labelled group of rows in a tile's list. */
export function ListGroup({ label, children }: { label: string; children: ReactNode }) {
  const headingId = useId();
  return (
    <section aria-labelledby={headingId} className="grid gap-1">
      <h3 id={headingId} className="pb-1 text-xs text-muted">
        {label}
      </h3>
      {children}
    </section>
  );
}
