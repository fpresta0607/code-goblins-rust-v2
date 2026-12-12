import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { PREFERENCES } from "./preferences";
import {
  findTile,
  isSameSelection,
  listTiles,
  moveTile,
  openTile,
  readTileLayout,
  removeTile,
  replaceTileContent,
  serializeTileLayout,
  swapTiles,
  TILE_LAYOUT_STORAGE_KEY,
  toggleMaximized,
  type SplitDirection,
  type Tile,
  type TileContent,
} from "./tile-layout";

const createId = () => crypto.randomUUID();

function isSameContent(a: TileContent, b: TileContent): boolean {
  if (a.kind === "goblin" && b.kind === "goblin") return a.chatId === b.chatId;
  if (a.kind === "artifact" && b.kind === "artifact") return a.chatId === b.chatId && a.turnId === b.turnId && a.blockId === b.blockId;
  if (a.kind === "terminal" && b.kind === "terminal") return a.sessionId === b.sessionId;
  if (a.kind === "files" && b.kind === "files") return a.projectId === b.projectId && a.path === b.path;
  if (a.kind === "browser" && b.kind === "browser") return a.projectId === b.projectId;
  return a.kind === b.kind;
}

function showsSame(a: TileContent, b: TileContent): boolean {
  if (a.kind === "settings" && b.kind === "settings") return a.section === b.section;
  if (a.kind === "git" && b.kind === "git") return a.section === b.section && a.projectId === b.projectId && isSameSelection(a.selection, b.selection);
  if (a.kind === "usage" && b.kind === "usage") return a.chatId === b.chatId;
  if (a.kind === "quests" && b.kind === "quests") return a.questId === b.questId;
  if (a.kind === "connections" && b.kind === "connections") return a.connectorId === b.connectorId;
  return true;
}

/** The tiles beside the CEO. The layout is a stored preference; closing a tile never stops a session. */
export function useTileArea() {
  const [layout, setLayout] = useState(() => readTileLayout(PREFERENCES.getItem(TILE_LAYOUT_STORAGE_KEY)));
  // The tile last asked for, and a count that moves even when the same tile is asked for again.
  const [focus, setFocus] = useState<{ tileId: string | null; revision: number }>({ tileId: null, revision: 0 });
  const [dropTargetId, setDropTargetId] = useState<string | null>(null);
  const [chosenIds, setChosenIds] = useState<ReadonlySet<string>>(() => new Set());
  const focusBeforeSwap = useRef<{ element: HTMLElement; tileId: string; label: string | null } | null>(null);
  const previous = useRef(layout);
  useEffect(() => {
    if (previous.current === layout) return;
    previous.current = layout;
    PREFERENCES.setItem(TILE_LAYOUT_STORAGE_KEY, serializeTileLayout(layout));
  }, [layout]);
  useLayoutEffect(() => {
    const kept = focusBeforeSwap.current;
    focusBeforeSwap.current = null;
    if (!kept || document.activeElement === kept.element) return;
    if (kept.element.isConnected) {
      kept.element.focus({ preventScroll: true });
      return;
    }
    const remounted = document.querySelector<HTMLElement>(`[data-tile-id="${CSS.escape(kept.tileId)}"]`);
    const sameControl = kept.label === null ? null : remounted?.querySelector<HTMLElement>(`[aria-label="${CSS.escape(kept.label)}"]`);
    (sameControl ?? remounted)?.focus({ preventScroll: true });
  }, [layout]);

  const tiles = listTiles(layout);
  const setFocusedId = (tileId: string) => setFocus((current) => ({ tileId, revision: current.revision + 1 }));

  /** Shows the tile that holds this content, opening one beside the anchor if none does. */
  const open = (content: TileContent, anchorId: string | null = null): void => {
    const existing = findTile(layout, (tile) => isSameContent(tile.content, content));
    if (existing) {
      setFocusedId(existing.id);
      const shown = showsSame(existing.content, content) ? layout : replaceTileContent(layout, existing.id, content);
      const isBehindAnother = shown.maximizedId !== null && shown.maximizedId !== existing.id;
      if (shown !== layout || isBehindAnother) setLayout(isBehindAnother ? { ...shown, maximizedId: null } : shown);
      return;
    }
    const tile: Tile = { id: createId(), content };
    setLayout(openTile(layout, tile, anchorId, "right", createId));
    setFocusedId(tile.id);
  };

  return {
    layout,
    tiles,
    focus,
    open,
    openLauncher: (anchorId: string | null) => open({ kind: "launcher", anchorId, placement: "right" }, anchorId),
    close: (tileId: string) => setLayout(removeTile(layout, tileId)),
    toggleMaximized: (tileId: string) => setLayout(toggleMaximized(layout, tileId)),
    canSwap: tiles.length > 1 && layout.maximizedId === null,
    dropTargetId,
    setDropTarget: setDropTargetId,
    swap: (firstId: string, secondId: string) => {
      const swapped = swapTiles(layout, firstId, secondId);
      if (swapped === layout) return;
      const focused = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      const holderId = focused?.closest<HTMLElement>("[data-tile-id]")?.dataset.tileId;
      focusBeforeSwap.current = focused && holderId ? { element: focused, tileId: holderId, label: focused.getAttribute("aria-label") } : null;
      setLayout(swapped);
    },
    /** Turns a launcher into the tool chosen in it, or shows that tool's tile if it is already open. */
    choose: (launcherId: string, content: TileContent) => {
      const existing = findTile(layout, (tile) => isSameContent(tile.content, content));
      if (existing) {
        const rest = removeTile(layout, launcherId);
        setLayout({ ...(content.kind === "settings" ? replaceTileContent(rest, existing.id, content) : rest), maximizedId: null });
        setFocusedId(existing.id);
      } else {
        if (findTile(layout, (tile) => tile.id === launcherId && tile.content.kind === "launcher")) setChosenIds((current) => new Set(current).add(launcherId));
        setLayout(replaceTileContent(layout, launcherId, content));
        setFocusedId(launcherId);
      }
    },
    backFrom: (tileId: string) =>
      chosenIds.has(tileId)
        ? () => {
            setLayout(replaceTileContent(layout, tileId, { kind: "launcher", anchorId: null, placement: "right" }));
            setFocusedId(tileId);
          }
        : undefined,
    placeLauncher: (launcher: Tile, anchorId: string | null, placement: SplitDirection) => {
      const moved: Tile = { id: launcher.id, content: { kind: "launcher", anchorId, placement } };
      setLayout(moveTile(layout, moved, anchorId, placement, createId));
    },
  };
}

export type TileArea = ReturnType<typeof useTileArea>;
