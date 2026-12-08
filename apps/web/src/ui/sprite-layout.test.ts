import test from "node:test";
import assert from "node:assert/strict";
import { SPRITE_COLUMNS, SPRITE_ROWS, spriteCells } from "./sprite-layout.ts";

test("spriteCells fills the whole 11 by 8 grid", () => {
  assert.equal(spriteCells().length, SPRITE_COLUMNS * SPRITE_ROWS);
});

test("spriteCells has 37 skin cells, 15 visor cells and the rest empty", () => {
  const count = (kind: string) => spriteCells().filter((cell) => cell.kind === kind).length;
  assert.equal(count("skin"), 37);
  assert.equal(count("visor"), 15);
  assert.equal(count("empty"), 36);
});

test("spriteCells gives every skin cell its Bayer delay", () => {
  const cells = spriteCells();
  const delays = (row: number) =>
    cells.slice(row * SPRITE_COLUMNS, (row + 1) * SPRITE_COLUMNS).map((cell) => (cell.kind === "skin" ? cell.delay : null));
  assert.deepEqual(delays(0), [null, null, null, null, 0, 8, 2, null, null, null, null]);
  assert.deepEqual(delays(2), [3, 11, null, 9, 3, 11, 1, 9, null, 11, 1]);
  assert.deepEqual(delays(7), [null, null, null, 5, 15, 7, 13, 5, null, null, null]);
});

test("spriteCells keeps the visor in the middle of the face", () => {
  const cells = spriteCells();
  for (const row of [4, 5, 6]) {
    const kinds = cells.slice(row * SPRITE_COLUMNS, (row + 1) * SPRITE_COLUMNS).map((cell) => cell.kind);
    assert.deepEqual(kinds.slice(3, 8), ["visor", "visor", "visor", "visor", "visor"]);
  }
});
