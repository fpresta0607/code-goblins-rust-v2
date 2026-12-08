import type { ReactNode } from "react";
import { joinClasses } from "./join-classes";

type PixelHeadingProps = {
  as?: "h1" | "h2" | "h3" | "p" | "span";
  size?: "lg" | "xl" | "hero";
  children: ReactNode;
  className?: string;
};

const SIZE_CLASSES = { lg: "text-lg leading-none", xl: "text-xl leading-tight", hero: "text-hero leading-tight" } as const;

export function PixelHeading({ as: Tag = "h2", size = "xl", children, className }: PixelHeadingProps) {
  return (
    <Tag className={joinClasses("bg-brand bg-clip-text font-display font-normal text-transparent", SIZE_CLASSES[size], className)}>
      {children}
    </Tag>
  );
}
