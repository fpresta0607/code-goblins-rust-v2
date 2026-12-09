import type { ReactNode } from "react";

export function ShowPair({ before, after }: { before: ReactNode; after: ReactNode }) {
  return (
    <div className="@container">
      <div className="grid grid-cols-1 items-start gap-3 @sm:grid-cols-2">
        {before}
        {after}
      </div>
    </div>
  );
}
