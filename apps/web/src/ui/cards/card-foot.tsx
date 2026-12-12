import type { ReactNode } from "react";

export function CardFoot({ children }: { children: ReactNode }) {
  return <div data-card-actions="" className="flex flex-wrap items-center justify-end gap-1">{children}</div>;
}
