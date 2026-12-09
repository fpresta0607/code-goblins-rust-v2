import type { ReactNode } from "react";

export function CardFoot({ children }: { children: ReactNode }) {
  return <div className="flex flex-wrap items-center justify-end gap-1">{children}</div>;
}
