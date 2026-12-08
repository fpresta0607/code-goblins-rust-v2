import { useState } from "react";
import type { ToolItem } from "../stream-items";
import { FoldLine } from "../ui/stream/fold-line";
import { ToolRow } from "./tool-row";

/** A long run of finished actions as one line with its count. A click shows the rows. */
export function ToolFold({ tools }: { tools: readonly ToolItem[] }) {
  const [isOpen, setIsOpen] = useState(false);
  return (
    <div className="grid grid-cols-1 gap-1">
      <FoldLine hasMark label={`${tools.length} actions`} isOpen={isOpen} onClick={() => setIsOpen((current) => !current)} />
      {isOpen && tools.map((tool) => <ToolRow key={tool.id} tool={tool} />)}
    </div>
  );
}
