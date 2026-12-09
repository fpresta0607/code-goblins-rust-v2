import type { ReactNode } from "react";
import { joinClasses } from "../join-classes";

export function Stream({ children, isDense = false }: { children: ReactNode; isDense?: boolean }) {
  return (
    <div className={joinClasses("grid min-h-0 grid-cols-1 content-start overflow-auto", isDense ? "gap-3 p-4 stream-text-dense" : "gap-4 p-6 stream-text leading-relaxed")}>
      {children}
    </div>
  );
}
