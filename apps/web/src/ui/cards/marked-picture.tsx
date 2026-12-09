import type { ReactNode } from "react";
import { Icon } from "../../Icon";
import { movedPoint, type Point } from "../../plan-notes";

type MarkedPictureProps = {
  title: string;
  point: Point | null;
  children: ReactNode;
  onPlace?: (point: Point) => void;
  onTakeNote?: () => void;
};

export function MarkedPicture({ title, point, children, onPlace, onTakeNote }: MarkedPictureProps) {
  const marker = point && (
    <span
      aria-hidden="true"
      style={{ left: `${point.x * 100}%`, top: `${point.y * 100}%` }}
      className="pointer-events-none absolute size-4 -translate-x-1/2 -translate-y-1/2 ring-2 ring-waiting ring-offset-1 ring-offset-sunk"
    />
  );
  return (
    <div className="grid justify-items-start gap-1">
      {onPlace ? (
        <button
          type="button"
          aria-label={`Point on ${title}`}
          onClick={(event) => {
            const box = event.currentTarget.getBoundingClientRect();
            onPlace({ x: (event.clientX - box.left) / box.width, y: (event.clientY - box.top) / box.height });
            onTakeNote?.();
          }}
          onKeyDown={(event) => {
            const moved = movedPoint(point, event.key);
            if (moved) {
              event.preventDefault();
              onPlace(moved);
            } else if (event.key === "Enter" || event.key === " ") {
              event.preventDefault();
              if (!point) onPlace({ x: 0.5, y: 0.5 });
              onTakeNote?.();
            }
          }}
          className="relative block w-shot max-w-full cursor-crosshair rounded-control"
        >
          {children}
          {marker}
        </button>
      ) : (
        <div className="relative w-shot max-w-full">
          {children}
          {marker}
        </div>
      )}
      <span className="flex items-center gap-2 text-xs text-muted">
        <Icon name="image" />
        {title}
      </span>
    </div>
  );
}
