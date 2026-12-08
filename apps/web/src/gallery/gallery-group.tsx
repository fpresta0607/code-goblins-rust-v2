import type { ReactNode } from "react";

export function GalleryGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="grid gap-3">
      <h3 className="font-semibold text-muted">{title}</h3>
      {children}
    </div>
  );
}
