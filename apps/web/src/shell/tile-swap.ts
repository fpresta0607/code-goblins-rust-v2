export type SwapDirection = "left" | "right" | "up" | "down";
export type TileBox = { id: string; left: number; top: number; right: number; bottom: number };

export const SWAP_KEYSHORTCUTS = "Alt+Shift+ArrowLeft Alt+Shift+ArrowRight Alt+Shift+ArrowUp Alt+Shift+ArrowDown";

const ARROWS: Readonly<Record<string, SwapDirection>> = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
const EDGE_TOLERANCE_PX = 2;

export function swapDirection(event: Pick<KeyboardEvent, "key" | "altKey" | "shiftKey" | "ctrlKey" | "metaKey">): SwapDirection | null {
  if (!event.altKey || !event.shiftKey || event.ctrlKey || event.metaKey) return null;
  return Object.hasOwn(ARROWS, event.key) ? ARROWS[event.key] : null;
}

export function tileBeside(boxes: readonly TileBox[], fromId: string, direction: SwapDirection): string | null {
  const from = boxes.find((box) => box.id === fromId);
  if (!from) return null;
  const isAcross = direction === "left" || direction === "right";
  const gap = (box: TileBox) =>
    Math.round(direction === "right" ? box.left - from.right : direction === "left" ? from.left - box.right : direction === "down" ? box.top - from.bottom : from.top - box.bottom);
  const overlap = (box: TileBox) => (isAcross ? Math.min(box.bottom, from.bottom) - Math.max(box.top, from.top) : Math.min(box.right, from.right) - Math.max(box.left, from.left));
  const beside = boxes.filter((box) => box.id !== fromId && gap(box) >= -EDGE_TOLERANCE_PX && overlap(box) > 0);
  beside.sort((a, b) => gap(a) - gap(b) || overlap(b) - overlap(a) || a.top - b.top || a.left - b.left);
  return beside[0]?.id ?? null;
}
