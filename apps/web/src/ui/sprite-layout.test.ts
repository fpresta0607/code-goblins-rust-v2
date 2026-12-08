import test from "node:test";
import assert from "node:assert/strict";
import { GOBLIN_ACTIVITIES, GOBLIN_LOOPS, SPRITE_SIZE, changedCells, frameStarts, loopTicks, stripPaths, type SpriteFrame } from "./sprite-layout.ts";

// A frame that redraws more than a quarter of the grid reads as a cut, not as a move.
const MAX_CHANGED_CELLS = (SPRITE_SIZE * SPRITE_SIZE) / 4;
const MAX_LOOP_TICKS = 24;
const WHOLE_CELL_ROW = new RegExp(`^[.sdve]{${SPRITE_SIZE}}$`);

const frames = (activity: (typeof GOBLIN_ACTIVITIES)[number]) => GOBLIN_LOOPS[activity].steps.map((step) => step.frame);

function assertMoves(before: SpriteFrame, after: SpriteFrame, label: string) {
  const changed = changedCells(before, after);
  assert.ok(changed >= 1, `${label} repeats a frame instead of holding it`);
  assert.ok(changed <= MAX_CHANGED_CELLS, `${label} redraws ${changed} cells`);
}

for (const activity of GOBLIN_ACTIVITIES) {
  const loop = GOBLIN_LOOPS[activity];

  test(`the ${activity} loop has between 6 and 10 frames`, () => {
    assert.ok(loop.steps.length >= 6 && loop.steps.length <= 10, `${loop.steps.length} frames`);
  });

  test(`every ${activity} frame has the grid's exact dimensions and only whole-cell marks`, () => {
    for (const frame of frames(activity)) {
      assert.equal(frame.length, SPRITE_SIZE);
      for (const row of frame) assert.match(row, WHOLE_CELL_ROW);
    }
  });

  test(`every ${activity} frame is held for a whole number of ticks, and the loop stays short`, () => {
    for (const step of loop.steps) assert.ok(Number.isInteger(step.ticks) && step.ticks >= 1, `${step.ticks} ticks`);
    assert.ok(loopTicks(loop) <= MAX_LOOP_TICKS, `${loopTicks(loop)} ticks`);
  });

  test(`consecutive ${activity} frames differ by whole cells, never by a cut`, () => {
    const all = frames(activity);
    for (let index = 1; index < all.length; index++) assertMoves(all[index - 1], all[index], `frame ${index}`);
  });

  test(`the ${activity} loop starts standing in the shared place, so a change of activity does not jump`, () => {
    const [first] = frames(activity);
    assert.equal(first[2].slice(4, 11), ".......");
    assert.equal(first[3].slice(4, 11), ".sssss.");
    assert.equal(first[14].slice(5, 10), "ss.ss");
    assert.equal(first[15], ".".repeat(SPRITE_SIZE));
  });

  test(`the ${activity} still is one of its frames`, () => {
    assert.ok(Number.isInteger(loop.still) && loop.still >= 0 && loop.still < loop.steps.length);
  });

  if (loop.isOnce) {
    test(`the ${activity} loop plays once and rests on its still`, () => {
      assert.equal(loop.still, loop.steps.length - 1);
    });
  } else {
    test(`the last ${activity} frame joins the first`, () => {
      const all = frames(activity);
      assertMoves(all[all.length - 1], all[0], "the seam");
    });
  }
}

test("only done and failed play once", () => {
  assert.deepEqual(
    GOBLIN_ACTIVITIES.filter((activity) => GOBLIN_LOOPS[activity].isOnce),
    ["done", "failed"],
  );
});

test("every activity has its own still frame", () => {
  const stills = GOBLIN_ACTIVITIES.map((activity) => GOBLIN_LOOPS[activity].steps[GOBLIN_LOOPS[activity].still].frame.join("\n"));
  assert.equal(new Set(stills).size, GOBLIN_ACTIVITIES.length);
});

test("frameStarts places each frame after the ticks held before it", () => {
  const frame = [".".repeat(SPRITE_SIZE)];
  const loop = { steps: [2, 1, 5].map((ticks) => ({ frame, ticks })), isOnce: false, still: 0 };
  assert.equal(loopTicks(loop), 8);
  assert.deepEqual(frameStarts(loop), [0, 0.25, 0.375]);
});

test("changedCells counts the cells that differ", () => {
  assert.equal(changedCells(["s.", ".."], ["s.", ".."]), 0);
  assert.equal(changedCells(["s.", ".."], [".s", ".d"]), 3);
});

test("stripPaths draws each run of one tone as one rectangle, frame after frame", () => {
  const empty = ".".repeat(SPRITE_SIZE);
  const frame = (rows: Readonly<Record<number, string>>): SpriteFrame =>
    Array.from({ length: SPRITE_SIZE }, (_, y) => (rows[y] ?? "").padEnd(SPRITE_SIZE, "."));
  assert.deepEqual(stripPaths([frame({ 0: "ss.d", 2: ".vve" }), frame({ 1: "e" }), [empty]]), {
    skin: "M0 0h2v1h-2z",
    shade: "M3 0h1v1h-1z",
    ink: "M1 2h2v1h-2z",
    glow: "M3 2h1v1h-1zM16 1h1v1h-1z",
  });
});
