import test from "node:test";
import assert from "node:assert/strict";
import {
  EMPTY_LAYOUT,
  findTile,
  insertTile,
  isSameSelection,
  listTiles,
  MAX_TILES,
  moveTile,
  openTile,
  readTileLayout,
  removeTile,
  replaceTileContent,
  serializeTileLayout,
  toggleMaximized,
  type GitSelection,
  type LayoutNode,
  type Tile,
  type TileLayout,
} from "./tile-layout.ts";

const goblin = (id: string): Tile => ({ id, content: { kind: "goblin", chatId: `chat-${id}` } });

function ids() {
  let next = 0;
  return () => `split-${++next}`;
}

/** Writes a layout as nested brackets: a row is (a b), a column is [a b]. */
function sketch(node: LayoutNode | null): string {
  if (!node) return "";
  if (node.type === "tile") return node.tile.id;
  const inner = node.children.map(sketch).join(" ");
  return node.direction === "right" ? `(${inner})` : `[${inner}]`;
}

function build(steps: readonly (readonly [string, string | null, "right" | "down"])[]): TileLayout {
  const createId = ids();
  return steps.reduce((layout, [id, anchorId, direction]) => insertTile(layout, goblin(id), anchorId, direction, createId), EMPTY_LAYOUT);
}

test("the first tile fills the area", () => {
  assert.equal(sketch(build([["a", null, "right"]]).root), "a");
});

const INSERT_CASES: readonly { name: string; steps: readonly (readonly [string, string | null, "right" | "down"])[]; expected: string }[] = [
  { name: "a second tile opens to the right", steps: [["a", null, "right"], ["b", "a", "right"]], expected: "(a b)" },
  { name: "a tile opens below its anchor", steps: [["a", null, "right"], ["b", "a", "down"]], expected: "[a b]" },
  { name: "a tile joins the row right after its anchor", steps: [["a", null, "right"], ["b", "a", "right"], ["c", "a", "right"]], expected: "(a c b)" },
  { name: "a tile below one tile of a row splits only that tile", steps: [["a", null, "right"], ["b", "a", "right"], ["c", "b", "down"]], expected: "(a [b c])" },
  { name: "a tile with no anchor goes to the edge of the whole area", steps: [["a", null, "right"], ["b", "a", "right"], ["c", null, "down"]], expected: "[(a b) c]" },
  { name: "a tile whose anchor is gone goes to the edge", steps: [["a", null, "right"], ["b", "missing", "right"]], expected: "(a b)" },
  { name: "edge tiles in the same direction share one split", steps: [["a", null, "right"], ["b", null, "right"], ["c", null, "right"]], expected: "(a b c)" },
];

for (const { name, steps, expected } of INSERT_CASES) {
  test(name, () => {
    assert.equal(sketch(build(steps).root), expected);
  });
}

test("closing a tile lifts its neighbour and merges splits that now run the same way", () => {
  const layout = build([["a", null, "right"], ["b", "a", "right"], ["c", "b", "down"], ["d", "c", "right"]]);
  assert.equal(sketch(layout.root), "(a [b (c d)])");
  assert.equal(sketch(removeTile(layout, "b").root), "(a c d)");
  assert.equal(sketch(removeTile(removeTile(layout, "c"), "d").root), "(a b)");
});

test("closing the last tile leaves no tiles, and closing an unknown tile changes nothing", () => {
  const layout = build([["a", null, "right"]]);
  assert.deepEqual(removeTile(layout, "a"), EMPTY_LAYOUT);
  assert.equal(sketch(removeTile(layout, "missing").root), "a");
});

test("maximize toggles, a new tile restores the area, and closing the maximized tile restores it", () => {
  const layout = build([["a", null, "right"], ["b", "a", "right"]]);
  const maximized = toggleMaximized(layout, "b");
  assert.equal(maximized.maximizedId, "b");
  assert.equal(toggleMaximized(maximized, "b").maximizedId, null);
  assert.equal(insertTile(maximized, goblin("c"), "b", "right", ids()).maximizedId, null);
  assert.equal(removeTile(maximized, "b").maximizedId, null);
  assert.equal(removeTile(maximized, "a").maximizedId, "b");
});

test("a launcher becomes the tool chosen in it and keeps its place", () => {
  const createId = ids();
  const launcher: Tile = { id: "new", content: { kind: "launcher", anchorId: "a", placement: "right" } };
  const layout = insertTile(insertTile(EMPTY_LAYOUT, goblin("a"), null, "right", createId), launcher, "a", "right", createId);
  const chosen = replaceTileContent(layout, "new", { kind: "command-center" });
  assert.equal(sketch(chosen.root), "(a new)");
  assert.deepEqual(findTile(chosen, (tile) => tile.id === "new")?.content, { kind: "command-center" });
});

test("a tile moves below its anchor and back to its right", () => {
  const layout = build([["a", null, "right"], ["b", "a", "right"]]);
  const below = moveTile(layout, goblin("b"), "a", "down", ids());
  assert.equal(sketch(below.root), "[a b]");
  assert.equal(sketch(moveTile(below, goblin("b"), "a", "right", ids()).root), "(a b)");
});

test("past the tile budget a new tile takes the launcher's place, or the last tile's", () => {
  const createId = ids();
  let layout = EMPTY_LAYOUT;
  for (let index = 0; index < MAX_TILES - 1; index++) layout = openTile(layout, goblin(`t${index}`), null, "right", createId);
  layout = openTile(layout, { id: "new", content: { kind: "launcher", anchorId: null, placement: "right" } }, "t0", "right", createId);
  assert.equal(listTiles(layout).length, MAX_TILES);

  const overLauncher = openTile(layout, goblin("extra"), null, "right", createId);
  assert.equal(listTiles(overLauncher).length, MAX_TILES);
  assert.deepEqual(findTile(overLauncher, (tile) => tile.id === "new")?.content, { kind: "goblin", chatId: "chat-extra" });

  const overLast = openTile(overLauncher, goblin("another"), null, "right", createId);
  const tiles = listTiles(overLast);
  assert.equal(tiles.length, MAX_TILES);
  assert.deepEqual(tiles[tiles.length - 1].content, { kind: "goblin", chatId: "chat-another" });
});

test("a layout survives a round trip through storage", () => {
  const layout = toggleMaximized(build([["a", null, "right"], ["b", "a", "right"], ["c", "b", "down"]]), "c");
  assert.deepEqual(readTileLayout(serializeTileLayout(layout)), layout);
});

test("Settings, Help, Usage and Quests tiles survive storage, with the goblin or quest each was opened on", () => {
  const createId = ids();
  let layout = EMPTY_LAYOUT;
  const contents = [{ kind: "settings" }, { kind: "help" }, { kind: "usage", chatId: null }, { kind: "usage", chatId: "pip-chat" }, { kind: "quests", questId: null }, { kind: "quests", questId: "login-fix" }] as const;
  contents.forEach((content, index) => {
    layout = openTile(layout, { id: `t${index}`, content }, null, "right", createId);
  });
  assert.deepEqual(listTiles(readTileLayout(serializeTileLayout(layout))).map((tile) => tile.content), contents);
});

test("Terminal and Connections tiles survive storage, with the terminal or connector each was opened on", () => {
  const createId = ids();
  let layout = EMPTY_LAYOUT;
  const contents = [{ kind: "terminal", sessionId: null }, { kind: "terminal", sessionId: "terminal-1" }, { kind: "connections", connectorId: null }, { kind: "connections", connectorId: "github" }] as const;
  contents.forEach((content, index) => {
    layout = openTile(layout, { id: `t${index}`, content }, null, "right", createId);
  });
  assert.deepEqual(listTiles(readTileLayout(serializeTileLayout(layout))).map((tile) => tile.content), contents);
});

test("Files and Git tiles survive storage, with the project, file, change or commit each was opened on", () => {
  const createId = ids();
  let layout = EMPTY_LAYOUT;
  const contents = [
    { kind: "files", projectId: null, path: null },
    { kind: "files", projectId: "atlas", path: "src/main.rs" },
    { kind: "git", projectId: null, selection: null },
    { kind: "git", projectId: "task-login-fix", selection: { kind: "change", path: "src/auth/session.rs" } },
    { kind: "git", projectId: "atlas", selection: { kind: "commit", id: "4f2a91c" } },
    { kind: "git", projectId: "studio", selection: null },
  ] as const;
  contents.forEach((content, index) => {
    layout = openTile(layout, { id: `t${index}`, content }, null, "right", createId);
  });
  assert.deepEqual(listTiles(readTileLayout(serializeTileLayout(layout))).map((tile) => tile.content), contents);
});

const SELECTION_CASES: readonly (readonly [GitSelection | null, GitSelection | null, boolean])[] = [
  [null, null, true],
  [null, { kind: "change", path: "a.rs" }, false],
  [{ kind: "change", path: "a.rs" }, { kind: "change", path: "a.rs" }, true],
  [{ kind: "change", path: "a.rs" }, { kind: "change", path: "b.rs" }, false],
  [{ kind: "commit", id: "4f2a91c" }, { kind: "commit", id: "4f2a91c" }, true],
  [{ kind: "commit", id: "4f2a91c" }, { kind: "change", path: "4f2a91c" }, false],
];

for (const [a, b, expected] of SELECTION_CASES) {
  test(`${JSON.stringify(a)} and ${JSON.stringify(b)} ${expected ? "show" : "do not show"} the same thing`, () => {
    assert.equal(isSameSelection(a, b), expected);
  });
}

const UNREADABLE: readonly { name: string; stored: string | null }[] = [
  { name: "a files tile opened on a file with no project", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "files", projectId: null, path: "README.md" } } }, maximizedId: null }) },
  { name: "a files tile opened on something that is not a path", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "files", projectId: "atlas", path: 3 } } }, maximizedId: null }) },
  { name: "a git tile with no project field", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "git", selection: null } } }, maximizedId: null }) },
  { name: "a git tile opened on something that is neither a change nor a commit", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "git", projectId: "atlas", selection: { kind: "branch", name: "main" } } } }, maximizedId: null }) },
  { name: "a git tile showing a change with no project", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "git", projectId: null, selection: { kind: "change", path: "a.rs" } } } }, maximizedId: null }) },
  { name: "a usage tile opened on something that is not a chat", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "usage", chatId: 7 } } }, maximizedId: null }) },
  { name: "a quests tile opened on something that is not a quest", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "quests", questId: ["login"] } } }, maximizedId: null }) },
  { name: "nothing stored", stored: null },
  { name: "text that is not JSON", stored: "{" },
  { name: "a value that is not a layout", stored: "[1,2]" },
  { name: "an unknown tile kind", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "browser" } } }, maximizedId: null }) },
  { name: "a terminal tile opened on something that is not a session", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "terminal", sessionId: 7 } } }, maximizedId: null }) },
  { name: "a connections tile opened on something that is not a connector", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "connections", connectorId: false } } }, maximizedId: null }) },
  { name: "a terminal tile with no session field", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "terminal" } } }, maximizedId: null }) },
  { name: "a goblin tile with no chat", stored: JSON.stringify({ root: { type: "tile", tile: { id: "a", content: { kind: "goblin" } } }, maximizedId: null }) },
  {
    name: "two tiles with one ID",
    stored: JSON.stringify({ root: { type: "split", id: "s", direction: "right", children: [{ type: "tile", tile: goblin("a") }, { type: "tile", tile: goblin("a") }] }, maximizedId: null }),
  },
  {
    name: "more tiles than the budget",
    stored: JSON.stringify({ root: { type: "split", id: "s", direction: "right", children: Array.from({ length: MAX_TILES + 1 }, (_, index) => ({ type: "tile", tile: goblin(`t${index}`) })) }, maximizedId: null }),
  },
];

for (const { name, stored } of UNREADABLE) {
  test(`${name} opens as no tiles`, () => {
    assert.deepEqual(readTileLayout(stored), EMPTY_LAYOUT);
  });
}

test("a stored maximized tile that no longer exists is forgotten", () => {
  const stored = JSON.stringify({ root: { type: "tile", tile: goblin("a") }, maximizedId: "gone" });
  assert.equal(readTileLayout(stored).maximizedId, null);
});
