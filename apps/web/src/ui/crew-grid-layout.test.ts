import test from "node:test";
import assert from "node:assert/strict";
import { crewColumns, nextSquare, PHONE_COLUMNS } from "./crew-grid-layout.ts";

const SQUARE = 136;
const GAP = 12;

const COLUMN_CASES: readonly (readonly [number, number])[] = [
  [100, 1],
  [280, 1],
  [284, 2],
  [431, 2],
  [432, 3],
  [700, 4],
  [1150, 7],
];

for (const [width, columns] of COLUMN_CASES) {
  test(`a tile ${width}px wide holds ${columns} ${columns === 1 ? "square" : "squares"} a row`, () => {
    assert.equal(crewColumns(width, SQUARE, GAP, false), columns);
  });
}

test("a phone shows two squares a row, whatever its width", () => {
  for (const width of [320, 390, 430, 700]) assert.equal(crewColumns(width, SQUARE, GAP, true), PHONE_COLUMNS);
});

test("arrows move one square across and one row down within the crew", () => {
  assert.equal(nextSquare(5, "ArrowRight", 4, 20), 6);
  assert.equal(nextSquare(5, "ArrowLeft", 4, 20), 4);
  assert.equal(nextSquare(5, "ArrowDown", 4, 20), 9);
  assert.equal(nextSquare(5, "ArrowUp", 4, 20), 1);
});

test("arrows run along the rows, so right from the end of a row is the start of the next", () => {
  assert.equal(nextSquare(3, "ArrowRight", 4, 20), 4);
  assert.equal(nextSquare(4, "ArrowLeft", 4, 20), 3);
});

test("arrows stop at the edges of the crew", () => {
  assert.equal(nextSquare(0, "ArrowLeft", 4, 20), 0);
  assert.equal(nextSquare(2, "ArrowUp", 4, 20), 2);
  assert.equal(nextSquare(19, "ArrowRight", 4, 20), 19);
  assert.equal(nextSquare(17, "ArrowDown", 4, 20), 17);
});

test("down from above a short last row stays where there is no square below", () => {
  assert.equal(nextSquare(6, "ArrowDown", 4, 9), 6);
  assert.equal(nextSquare(4, "ArrowDown", 4, 9), 8);
});

test("Home and End go to the first and the last square", () => {
  assert.equal(nextSquare(7, "Home", 4, 20), 0);
  assert.equal(nextSquare(7, "End", 4, 20), 19);
});

test("other keys move nothing", () => {
  for (const key of ["Enter", " ", "Tab", "a"]) assert.equal(nextSquare(7, key, 4, 20), null);
});
