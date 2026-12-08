import type { ReactNode } from "react";
import { Goblin } from "../goblin";
import { PixelHeading } from "../pixel-heading";

export function CommandCenterPanel({ children, isWaiting = true }: { children: ReactNode; isWaiting?: boolean }) {
  return (
    <div className="wall-review grid h-full grid-cols-1 content-start gap-4 px-6 pt-4 pb-6">
      <div className="flex items-center gap-4">
        <Goblin persona="ceo" state={isWaiting ? "waiting" : "idle"} size="lg" />
        <PixelHeading size="xl">Command Center</PixelHeading>
      </div>
      {children}
    </div>
  );
}
