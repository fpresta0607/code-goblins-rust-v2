export type TextZoom = -1 | 0 | 1 | 2;

export const TEXT_ZOOM_STORAGE_KEY = "goblins-text-zoom";
const TEXT_ZOOMS: readonly TextZoom[] = [-1, 0, 1, 2];

type ZoomKey = { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean };
type ZoomKeyPress = ZoomKey & { preventDefault: () => void };
type ZoomRoot = Pick<Element, "setAttribute" | "removeAttribute">;
type ZoomStorage = Pick<Storage, "getItem" | "setItem">;

function isTextZoom(value: number): value is TextZoom {
  return TEXT_ZOOMS.some((zoom) => zoom === value);
}

export function readTextZoom(storage: Pick<Storage, "getItem">): TextZoom {
  const stored = storage.getItem(TEXT_ZOOM_STORAGE_KEY);
  const step = stored ? Number(stored) : 0;
  return isTextZoom(step) ? step : 0;
}

const TEXT_ZOOM_NAMES: Readonly<Record<TextZoom, string>> = { "-1": "Small", 0: "Normal", 1: "Large", 2: "Largest" };

export function textZoomName(zoom: TextZoom): string {
  return TEXT_ZOOM_NAMES[zoom];
}

export function nearTextZoom(current: TextZoom, by: 1 | -1): TextZoom | null {
  const next = current + by;
  return isTextZoom(next) ? next : null;
}

function stepped(current: TextZoom, by: 1 | -1): TextZoom {
  return nearTextZoom(current, by) ?? current;
}

export function nextTextZoom(event: ZoomKey, current: TextZoom): TextZoom | null {
  if (!(event.ctrlKey || event.metaKey) || event.altKey) return null;
  if (event.key === "=" || event.key === "+") return stepped(current, 1);
  if (event.key === "-") return stepped(current, -1);
  if (event.key === "0") return 0;
  return null;
}

export function applyTextZoom(zoom: TextZoom, root: ZoomRoot): void {
  if (zoom === 0) root.removeAttribute("data-text-zoom");
  else root.setAttribute("data-text-zoom", String(zoom));
}

const zoomListeners = new Set<() => void>();

export function subscribeTextZoom(listener: () => void): () => void {
  zoomListeners.add(listener);
  return () => void zoomListeners.delete(listener);
}

export function persistTextZoom(zoom: TextZoom, storage: Pick<Storage, "setItem">): void {
  storage.setItem(TEXT_ZOOM_STORAGE_KEY, String(zoom));
  for (const listener of zoomListeners) listener();
}

export function stepTextZoom(event: ZoomKeyPress, storage: ZoomStorage, root: ZoomRoot): void {
  const next = nextTextZoom(event, readTextZoom(storage));
  if (next === null) return;
  event.preventDefault();
  applyTextZoom(next, root);
  persistTextZoom(next, storage);
}
