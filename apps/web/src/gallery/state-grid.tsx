import type { ReactNode } from "react";
import { GalleryGroup } from "./gallery-group";

/** A titled group of state tiles: one column on a phone, up to three on a desktop. */
export function StateGrid({ title, children }: { title: string; children: ReactNode }) {
  return (
    <GalleryGroup title={title}>
      <div className="grid items-start gap-6 md:grid-cols-2 xl:grid-cols-3">{children}</div>
    </GalleryGroup>
  );
}
