import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";
import { swapDirection, tileBeside, type TileBox } from "./tile-swap";
import type { TileArea } from "./use-tile-area";

const DRAG_DISTANCE_PX = 4;

const isOnButton = (target: EventTarget) => target instanceof Element && target.closest("button") !== null;

const isTyping = (target: EventTarget) =>
  target instanceof HTMLElement && (target.isContentEditable || target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement);

function tileAt(x: number, y: number): string | null {
  return document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-tile-id]")?.dataset.tileId ?? null;
}

function tileBoxes(): TileBox[] {
  return [...document.querySelectorAll<HTMLElement>("[data-tile-id]")].flatMap((element) => {
    const id = element.dataset.tileId;
    if (!id) return [];
    const { left, top, right, bottom } = element.getBoundingClientRect();
    return [{ id, left, top, right, bottom }];
  });
}

export function useTileSwap(tileId: string, tiles: TileArea) {
  const press = useRef<{ pointerId: number; x: number; y: number } | null>(null);
  const [isDragging, setIsDragging] = useState(false);
  const { setDropTarget } = tiles;

  const stop = useCallback(() => {
    press.current = null;
    setIsDragging(false);
    setDropTarget(null);
  }, [setDropTarget]);

  useEffect(() => {
    if (!isDragging) return;
    const cancelOnEscape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      stop();
    };
    window.addEventListener("keydown", cancelOnEscape, true);
    return () => window.removeEventListener("keydown", cancelOnEscape, true);
  }, [isDragging, stop]);

  const targetAt = (x: number, y: number) => {
    const found = tileAt(x, y);
    return found === tileId ? null : found;
  };

  if (!tiles.canSwap) return { isDropTarget: false, titleDrag: undefined, onKeyDown: undefined };

  return {
    isDropTarget: tiles.dropTargetId === tileId,
    titleDrag: {
      onMouseDown: (event: MouseEvent<HTMLElement>) => {
        if (!isOnButton(event.target)) event.preventDefault();
      },
      onPointerDown: (event: PointerEvent<HTMLElement>) => {
        if (event.button !== 0 || isOnButton(event.target)) return;
        press.current = { pointerId: event.pointerId, x: event.clientX, y: event.clientY };
        event.currentTarget.setPointerCapture(event.pointerId);
      },
      onPointerMove: (event: PointerEvent<HTMLElement>) => {
        const start = press.current;
        if (!start || start.pointerId !== event.pointerId) return;
        if (!isDragging && Math.hypot(event.clientX - start.x, event.clientY - start.y) < DRAG_DISTANCE_PX) return;
        setIsDragging(true);
        setDropTarget(targetAt(event.clientX, event.clientY));
      },
      onPointerUp: (event: PointerEvent<HTMLElement>) => {
        const target = isDragging && press.current ? targetAt(event.clientX, event.clientY) : null;
        stop();
        if (target) tiles.swap(tileId, target);
      },
      onPointerCancel: stop,
    },
    onKeyDown: (event: KeyboardEvent<HTMLElement>) => {
      const direction = swapDirection(event);
      if (direction === null || isTyping(event.target)) return;
      const besideId = tileBeside(tileBoxes(), tileId, direction);
      if (besideId === null) return;
      event.preventDefault();
      tiles.swap(tileId, besideId);
    },
  };
}
