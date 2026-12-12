import type { ReactNode } from "react";
import { joinClasses } from "../ui/join-classes";

type AppWindowProps = { title: string; isTall?: boolean; isCollapsed?: boolean; children: ReactNode };

export function AppWindow({ title, isTall = false, isCollapsed = false, children }: AppWindowProps) {
  return (
    <div className="grid gap-3">
      <h3 className="font-semibold text-muted">{title}</h3>
      <div
        className={joinClasses(
          "grid grid-cols-1 overflow-hidden rounded-surface bg-canvas ring-1 ring-divider",
          isCollapsed ? "lg:grid-app-collapsed" : "lg:grid-app",
          isTall ? "h-scene-tall" : "h-scene",
        )}
      >
        {children}
      </div>
    </div>
  );
}
