import type { ReactNode } from "react";

/** The body of a tile that is a list of groups. */
export function PanelBody({ children }: { children: ReactNode }) {
  return <div className="grid content-start gap-4 px-4 pt-2 pb-6">{children}</div>;
}
