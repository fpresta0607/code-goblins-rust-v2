import type { ReactNode } from "react";

type GallerySectionProps = { id: string; title: string; children: ReactNode };

export function GallerySection({ id, title, children }: GallerySectionProps) {
  return (
    <section className="grid gap-6" aria-labelledby={`${id}-heading`}>
      <h2 id={`${id}-heading`} className="font-display text-lg">
        {title}
      </h2>
      {children}
    </section>
  );
}
