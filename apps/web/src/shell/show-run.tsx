import { useState } from "react";
import type { Show } from "../shows-api";
import { FoldLine } from "../ui/stream/fold-line";
import { ShowView } from "./show-view";
import { isFoldedRun } from "./shows-model";

export function ShowRun({ shows }: { shows: readonly Show[] }) {
  const [isOpen, setIsOpen] = useState(false);
  const views = shows.map((show) => <ShowView key={show.seq} show={show} />);
  if (!isFoldedRun(shows)) return <>{views}</>;
  return (
    <div className="grid grid-cols-1 gap-4">
      <FoldLine icon="images" label={`${shows.length} shows`} isOpen={isOpen} onClick={() => setIsOpen((current) => !current)} />
      {isOpen && views}
    </div>
  );
}
