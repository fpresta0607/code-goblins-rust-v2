import type { ReactNode } from "react";
import { A2uiSurfaces, useA2uiSurfaces } from "../a2ui-surfaces";

type A2uiBodyProps = { raw: string; unreadable: ReactNode };

export default function A2uiBody({ raw, unreadable }: A2uiBodyProps) {
  const loaded = useA2uiSurfaces(raw, true);
  if (loaded.status === "invalid") return unreadable;
  if (loaded.status === "loading") return null;
  return (
    <div data-feature="component" className="a2ui grid max-w-measure min-w-0 grid-cols-1 gap-3">
      <A2uiSurfaces surfaces={loaded.surfaces} />
    </div>
  );
}
