import { useId, type HTMLAttributes, type ReactNode } from "react";

type ListGroupProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & { label: string; children: ReactNode };

/** One labelled group of rows in a tile's list. A group, not a landmark: a tile holds many. */
export function ListGroup({ label, children, "data-feature": feature }: ListGroupProps) {
  const headingId = useId();
  return (
    <div role="group" aria-labelledby={headingId} data-feature={feature} className="grid gap-1">
      <h3 id={headingId} className="pb-1 text-xs text-muted">
        {label}
      </h3>
      {children}
    </div>
  );
}
