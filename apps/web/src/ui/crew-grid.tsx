import { useState, type KeyboardEvent } from "react";
import { nextSquare } from "./crew-grid-layout";
import { CrewSquare, type CrewSquareProps } from "./crew-square";
import { useCrewColumns } from "./use-crew-columns";

export type CrewGridSquare = Omit<CrewSquareProps, "index" | "isTabStop" | "onFocus"> & { id: string };

type CrewGridProps = {
  label: string;
  squares: readonly CrewGridSquare[];
  isPhone: boolean;
};

const SQUARE_KEYS = "ArrowLeft ArrowRight ArrowUp ArrowDown Home End";

export function CrewGrid({ label, squares, isPhone }: CrewGridProps) {
  const { ref, columns } = useCrewColumns(isPhone);
  const [activeIndex, setActiveIndex] = useState(0);
  const tabStop = Math.min(activeIndex, squares.length - 1);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const square = event.target instanceof HTMLElement ? event.target.closest<HTMLElement>("[data-square]") : null;
    if (!square) return;
    const next = nextSquare(Number(square.dataset.square), event.key, columns, squares.length);
    if (next === null) return;
    event.preventDefault();
    setActiveIndex(next);
    ref.current?.querySelector<HTMLElement>(`[data-square="${next}"]`)?.focus();
  };

  return (
    <div
      ref={ref}
      role="group"
      aria-label={label}
      aria-keyshortcuts={SQUARE_KEYS}
      onKeyDown={onKeyDown}
      className="grid gap-3"
      style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}
    >
      {squares.map(({ id, ...square }, index) => (
        <CrewSquare key={id} {...square} index={index} isTabStop={index === tabStop} onFocus={() => setActiveIndex(index)} />
      ))}
    </div>
  );
}
