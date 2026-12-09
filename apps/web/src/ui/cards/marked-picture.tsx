import type { ReactNode } from "react";
import { Icon } from "../../Icon";
import { movedPoint, type Point } from "../../plan-notes";
import { NoteNumber } from "./note-number";

export type PictureMark = Point & { number: number; isWriting: boolean; isFocused: boolean };

type MarkedPictureProps = {
  title: string;
  point: Point | null;
  marks: readonly PictureMark[];
  children: ReactNode;
  onPlace?: (point: Point) => void;
  onTakeNote?: () => void;
  onGoToNote?: (number: number) => void;
};

export function MarkedPicture({ title, point, marks, children, onPlace, onTakeNote, onGoToNote }: MarkedPictureProps) {
  return (
    <div className="grid justify-items-start gap-1">
      <div className="relative w-shot max-w-full">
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
            className="block w-full cursor-crosshair rounded-control"
          >
            {children}
          </button>
        ) : (
          children
        )}
        {marks.map((mark) => (
          <span
            key={mark.number}
            style={{ left: `${mark.x * 100}%`, top: `${mark.y * 100}%` }}
            className="pointer-events-none absolute size-4 -translate-x-1/2 -translate-y-1/2"
          >
            <span aria-hidden="true" className="absolute inset-0 ring-2 ring-waiting ring-offset-1 ring-offset-sunk" />
            <NoteNumber
              number={mark.number}
              isFocused={mark.isFocused}
              isAtCorner
              onPress={mark.isWriting || !onGoToNote ? undefined : () => onGoToNote(mark.number)}
              className="pointer-events-auto absolute bottom-full left-full"
            />
          </span>
        ))}
      </div>
      <span className="flex items-center gap-2 text-xs text-muted">
        <Icon name="image" />
        {title}
      </span>
    </div>
  );
}
