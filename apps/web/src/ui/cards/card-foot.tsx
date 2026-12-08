import type { ReactNode } from "react";

export function CardFoot({ children }: { children: ReactNode }) {
  return <div className="flex items-center gap-1">{children}</div>;
}
