import type { ReactNode } from "react";
import { Goblin } from "../goblin";
import { PixelHeading } from "../pixel-heading";

export function CommandCenterPanel({ children }: { children: ReactNode }) {
  return (
    <div className="wall-review grid h-full content-start gap-4 px-6 pt-4 pb-6">
      <div className="flex items-center gap-4">
        <Goblin persona="ceo" state="waiting" size="lg" />
        <PixelHeading size="xl">Command Center</PixelHeading>
      </div>
      {children}
    </div>
  );
}
