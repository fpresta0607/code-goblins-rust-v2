import test from "node:test";
import assert from "node:assert/strict";
import { swapDirection, tileBeside, type SwapDirection, type TileBox } from "./tile-swap.ts";

const box = (id: string, left: number, top: number, right: number, bottom: number): TileBox => ({ id, left, top, right, bottom });

const KEY_CASES: readonly { name: string; event: { key: string; altKey: boolean; shiftKey: boolean; ctrlKey: boolean; metaKey: boolean }; expected: SwapDirection | null }[] = [
  { name: "Alt Shift Left", event: { key: "ArrowLeft", altKey: true, shiftKey: true, ctrlKey: false, metaKey: false }, expected: "left" },
  { name: "Alt Shift Right", event: { key: "ArrowRight", altKey: true, shiftKey: true, ctrlKey: false, metaKey: false }, expected: "right" },
  { name: "Alt Shift Up", event: { key: "ArrowUp", altKey: true, shiftKey: true, ctrlKey: false, metaKey: false }, expected: "up" },
  { name: "Alt Shift Down", event: { key: "ArrowDown", altKey: true, shiftKey: true, ctrlKey: false, metaKey: false }, expected: "down" },
  { name: "Alt Left alone", event: { key: "ArrowLeft", altKey: true, shiftKey: false, ctrlKey: false, metaKey: false }, expected: null },
  { name: "Shift Left alone", event: { key: "ArrowLeft", altKey: false, shiftKey: true, ctrlKey: false, metaKey: false }, expected: null },
  { name: "Ctrl Alt Shift Left", event: { key: "ArrowLeft", altKey: true, shiftKey: true, ctrlKey: true, metaKey: false }, expected: null },
  { name: "Meta Alt Shift Left", event: { key: "ArrowLeft", altKey: true, shiftKey: true, ctrlKey: false, metaKey: true }, expected: null },
  { name: "Alt Shift Tab", event: { key: "Tab", altKey: true, shiftKey: true, ctrlKey: false, metaKey: false }, expected: null },
];

for (const { name, event, expected } of KEY_CASES) {
  test(`${name} ${expected ? `swaps a tile ${expected}` : "swaps nothing"}`, () => {
    assert.equal(swapDirection(event), expected);
  });
}

const SIDE_BY_SIDE = [box("a", 0, 0, 400, 800), box("b", 401, 0, 800, 800)];
const ONE_BESIDE_TWO = [box("a", 0, 0, 400, 800), box("b", 401, 0, 800, 400), box("c", 401, 401, 800, 800)];
const UNEVEN_GRID = [box("a", 0, 0, 300, 400), box("b", 301, 0, 800, 400), box("c", 0, 401, 600, 800), box("d", 601, 401, 800, 800)];

const BESIDE_CASES: readonly { name: string; boxes: readonly TileBox[]; from: string; direction: SwapDirection; expected: string | null }[] = [
  { name: "the tile to the right", boxes: SIDE_BY_SIDE, from: "a", direction: "right", expected: "b" },
  { name: "the tile to the left", boxes: SIDE_BY_SIDE, from: "b", direction: "left", expected: "a" },
  { name: "nothing past the left edge", boxes: SIDE_BY_SIDE, from: "a", direction: "left", expected: null },
  { name: "nothing below a full-height tile", boxes: SIDE_BY_SIDE, from: "a", direction: "down", expected: null },
  { name: "the upper of two equal tiles to the right", boxes: ONE_BESIDE_TWO, from: "a", direction: "right", expected: "b" },
  { name: "the tile below", boxes: ONE_BESIDE_TWO, from: "b", direction: "down", expected: "c" },
  { name: "the tile above", boxes: ONE_BESIDE_TWO, from: "c", direction: "up", expected: "b" },
  { name: "the tall tile to the left of a lower tile", boxes: ONE_BESIDE_TWO, from: "c", direction: "left", expected: "a" },
  { name: "the lower tile that shares most of the edge", boxes: UNEVEN_GRID, from: "b", direction: "down", expected: "c" },
  { name: "the upper tile that shares most of the edge", boxes: UNEVEN_GRID, from: "d", direction: "up", expected: "b" },
  { name: "nothing for a tile that is gone", boxes: SIDE_BY_SIDE, from: "missing", direction: "right", expected: null },
];

for (const { name, boxes, from, direction, expected } of BESIDE_CASES) {
  test(`moving ${from} ${direction} finds ${name}`, () => {
    assert.equal(tileBeside(boxes, from, direction), expected);
  });
}
