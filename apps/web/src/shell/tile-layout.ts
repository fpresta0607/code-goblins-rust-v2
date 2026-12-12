import { isGitSection, type GitSection } from "../ui/git/git-sections.ts";
import { isSettingsSection, type SettingsSectionId } from "../ui/settings-sections.ts";
import type { ArtifactView } from "../workspace-layout.ts";

export type SplitDirection = "right" | "down";
export type GitSelection = { kind: "change"; path: string } | { kind: "commit"; id: string } | { kind: "pull-request"; projectId: string; number: number };

export type TileContent =
  | { kind: "goblin"; chatId: string }
  | ArtifactView
  | { kind: "crew" }
  | { kind: "command-center" }
  | { kind: "settings"; section: SettingsSectionId | null }
  | { kind: "help" }
  | { kind: "usage"; chatId: string | null }
  | { kind: "quests"; questId: string | null }
  | { kind: "terminal"; sessionId: string | null }
  | { kind: "connections"; connectorId: string | null }
  | { kind: "browser"; projectId: string | null }
  | { kind: "files"; projectId: null; path: null }
  | { kind: "files"; projectId: string; path: string | null }
  | { kind: "git"; section: GitSection; projectId: string | null; selection: GitSelection | null }
  | { kind: "launcher"; anchorId: string | null; placement: SplitDirection };

export type Tile = { id: string; content: TileContent };

export type LayoutNode = { type: "tile"; tile: Tile } | { type: "split"; id: string; direction: SplitDirection; children: readonly LayoutNode[] };

export type TileLayout = { root: LayoutNode | null; maximizedId: string | null };

export const EMPTY_LAYOUT: TileLayout = { root: null, maximizedId: null };
export const MAX_TILES = 6;
export const TILE_LAYOUT_STORAGE_KEY = "goblins-tiles";
const MAX_DEPTH = 8;

export function listTiles(layout: TileLayout): Tile[] {
  const collect = (node: LayoutNode): Tile[] => (node.type === "tile" ? [node.tile] : node.children.flatMap(collect));
  return layout.root ? collect(layout.root) : [];
}

export function findTile(layout: TileLayout, matches: (tile: Tile) => boolean): Tile | undefined {
  return listTiles(layout).find(matches);
}

/** Drops emptied splits, lifts a lone child, and merges a split into a parent that runs the same way. */
function tidy(node: LayoutNode): LayoutNode | null {
  if (node.type === "tile") return node;
  const children = node.children.flatMap((child) => {
    const tidied = tidy(child);
    if (!tidied) return [];
    return tidied.type === "split" && tidied.direction === node.direction ? tidied.children : [tidied];
  });
  if (children.length === 0) return null;
  if (children.length === 1) return children[0];
  return { ...node, children };
}

function placeBeside(node: LayoutNode, anchorId: string, tile: Tile, direction: SplitDirection, splitId: string): LayoutNode {
  if (node.type === "tile") {
    if (node.tile.id !== anchorId) return node;
    return { type: "split", id: splitId, direction, children: [node, { type: "tile", tile }] };
  }
  const anchorIndex = node.children.findIndex((child) => child.type === "tile" && child.tile.id === anchorId);
  if (anchorIndex >= 0 && node.direction === direction) {
    const children = [...node.children];
    children.splice(anchorIndex + 1, 0, { type: "tile", tile });
    return { ...node, children };
  }
  return { ...node, children: node.children.map((child) => placeBeside(child, anchorId, tile, direction, splitId)) };
}

/** Adds a tile right of or below its anchor, or at the edge of the whole area when the anchor is gone. */
export function insertTile(layout: TileLayout, tile: Tile, anchorId: string | null, direction: SplitDirection, createId: () => string): TileLayout {
  const leaf: LayoutNode = { type: "tile", tile };
  if (!layout.root) return { root: leaf, maximizedId: null };
  const hasAnchor = listTiles(layout).some((candidate) => candidate.id === anchorId);
  const atEdge: LayoutNode = { type: "split", id: createId(), direction, children: [layout.root, leaf] };
  const root = hasAnchor && anchorId !== null ? placeBeside(layout.root, anchorId, tile, direction, atEdge.id) : atEdge;
  return { root: tidy(root), maximizedId: null };
}

export function removeTile(layout: TileLayout, tileId: string): TileLayout {
  const prune = (node: LayoutNode): LayoutNode | null => {
    if (node.type === "tile") return node.tile.id === tileId ? null : node;
    return tidy({ ...node, children: node.children.flatMap((child) => prune(child) ?? []) });
  };
  return { root: layout.root ? prune(layout.root) : null, maximizedId: layout.maximizedId === tileId ? null : layout.maximizedId };
}

export function replaceTileContent(layout: TileLayout, tileId: string, content: TileContent): TileLayout {
  const swap = (node: LayoutNode): LayoutNode => {
    if (node.type === "tile") return node.tile.id === tileId ? { type: "tile", tile: { id: tileId, content } } : node;
    return { ...node, children: node.children.map(swap) };
  };
  return { ...layout, root: layout.root ? swap(layout.root) : null };
}

export function moveTile(layout: TileLayout, tile: Tile, anchorId: string | null, direction: SplitDirection, createId: () => string): TileLayout {
  return insertTile(removeTile(layout, tile.id), tile, anchorId, direction, createId);
}

export function swapTiles(layout: TileLayout, firstId: string, secondId: string): TileLayout {
  const first = findTile(layout, (tile) => tile.id === firstId);
  const second = findTile(layout, (tile) => tile.id === secondId);
  if (!layout.root || !first || !second || first === second || layout.maximizedId !== null) return layout;
  const exchange = (node: LayoutNode): LayoutNode => {
    if (node.type === "split") return { ...node, children: node.children.map(exchange) };
    if (node.tile.id === firstId) return { type: "tile", tile: second };
    if (node.tile.id === secondId) return { type: "tile", tile: first };
    return node;
  };
  return { ...layout, root: exchange(layout.root) };
}

export function toggleMaximized(layout: TileLayout, tileId: string): TileLayout {
  return { ...layout, maximizedId: layout.maximizedId === tileId ? null : tileId };
}

/** Keeps the area within its tile budget: a new tile takes the place of the launcher, or of the last tile. */
export function openTile(layout: TileLayout, tile: Tile, anchorId: string | null, direction: SplitDirection, createId: () => string): TileLayout {
  const tiles = listTiles(layout);
  if (tiles.length < MAX_TILES) return insertTile(layout, tile, anchorId, direction, createId);
  const replaced = tiles.find((candidate) => candidate.content.kind === "launcher") ?? tiles[tiles.length - 1];
  const swapped = replaceTileContent(layout, replaced.id, tile.content);
  return { ...swapped, maximizedId: null };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function isDirection(value: unknown): value is SplitDirection {
  return value === "right" || value === "down";
}

function readSelection(value: unknown): GitSelection | null | undefined {
  if (value === null) return null;
  if (!isRecord(value)) return undefined;
  if (value.kind === "change" && typeof value.path === "string") return { kind: "change", path: value.path };
  if (value.kind === "commit" && typeof value.id === "string") return { kind: "commit", id: value.id };
  if (value.kind === "pull-request" && typeof value.projectId === "string" && Number.isSafeInteger(value.number) && Number(value.number) >= 1) {
    return { kind: "pull-request", projectId: value.projectId, number: Number(value.number) };
  }
  return undefined;
}

export function isSameSelection(a: GitSelection | null, b: GitSelection | null): boolean {
  if (a === null || b === null) return a === b;
  if (a.kind === "change" && b.kind === "change") return a.path === b.path;
  if (a.kind === "commit" && b.kind === "commit") return a.id === b.id;
  return a.kind === "pull-request" && b.kind === "pull-request" && a.projectId === b.projectId && a.number === b.number;
}

function readContent(value: unknown): TileContent | null {
  if (!isRecord(value)) return null;
  if (value.kind === "artifact") {
    const { chatId, turnId, blockId } = value;
    if (typeof chatId !== "string" || !chatId || typeof turnId !== "string" || !turnId || typeof blockId !== "string" || !blockId) return null;
    return { kind: "artifact", chatId, turnId, blockId };
  }
  if (value.kind === "goblin" && typeof value.chatId === "string") return { kind: "goblin", chatId: value.chatId };
  if (value.kind === "command-center" || value.kind === "help" || value.kind === "crew") return { kind: value.kind };
  if (value.kind === "settings") return { kind: "settings", section: isSettingsSection(value.section) ? value.section : null };
  if (value.kind === "usage" && (value.chatId === null || typeof value.chatId === "string")) return { kind: "usage", chatId: value.chatId };
  if (value.kind === "quests" && (value.questId === null || typeof value.questId === "string")) return { kind: "quests", questId: value.questId };
  if (value.kind === "terminal" && (value.sessionId === null || typeof value.sessionId === "string")) return { kind: "terminal", sessionId: value.sessionId };
  if (value.kind === "connections" && (value.connectorId === null || typeof value.connectorId === "string")) return { kind: "connections", connectorId: value.connectorId };
  if (value.kind === "browser" && (value.projectId === null || typeof value.projectId === "string")) return { kind: "browser", projectId: value.projectId };
  if (value.kind === "files" && value.projectId === null && value.path === null) return { kind: "files", projectId: null, path: null };
  if (value.kind === "files" && typeof value.projectId === "string" && (value.path === null || typeof value.path === "string")) return { kind: "files", projectId: value.projectId, path: value.path };
  const selection = readSelection(value.selection);
  const isProjectFree = selection === null || selection?.kind === "pull-request";
  if (value.kind === "git" && isGitSection(value.section) && (typeof value.projectId === "string" || (value.projectId === null && isProjectFree)) && selection !== undefined) {
    return { kind: "git", section: value.section, projectId: value.projectId, selection };
  }
  if (value.kind === "launcher" && isDirection(value.placement) && (value.anchorId === null || typeof value.anchorId === "string")) {
    return { kind: "launcher", anchorId: value.anchorId, placement: value.placement };
  }
  return null;
}

function readNode(value: unknown, depth: number, seenIds: Set<string>): LayoutNode | null {
  if (!isRecord(value) || depth > MAX_DEPTH) return null;
  if (value.type === "tile" && isRecord(value.tile) && typeof value.tile.id === "string" && !seenIds.has(value.tile.id)) {
    const content = readContent(value.tile.content);
    if (!content) return null;
    seenIds.add(value.tile.id);
    return { type: "tile", tile: { id: value.tile.id, content } };
  }
  if (value.type === "split" && typeof value.id === "string" && isDirection(value.direction) && Array.isArray(value.children)) {
    const children: LayoutNode[] = [];
    for (const child of value.children) {
      const node = readNode(child, depth + 1, seenIds);
      if (!node) return null;
      children.push(node);
    }
    return { type: "split", id: value.id, direction: value.direction, children };
  }
  return null;
}

/** A stored layout is a preference. Anything unreadable or over budget opens as no tiles. */
export function readTileLayout(serialized: string | null): TileLayout {
  if (!serialized) return EMPTY_LAYOUT;
  let value: unknown;
  try {
    value = JSON.parse(serialized);
  } catch {
    return EMPTY_LAYOUT;
  }
  if (!isRecord(value) || value.root === null) return EMPTY_LAYOUT;
  const seenIds = new Set<string>();
  const root = readNode(value.root, 0, seenIds);
  if (!root || seenIds.size > MAX_TILES) return EMPTY_LAYOUT;
  const maximizedId = typeof value.maximizedId === "string" && seenIds.has(value.maximizedId) ? value.maximizedId : null;
  return { root: tidy(root), maximizedId };
}

export function serializeTileLayout(layout: TileLayout): string {
  return JSON.stringify(layout);
}
