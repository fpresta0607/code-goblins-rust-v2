import test from "node:test";
import assert from "node:assert/strict";
import { DIFF_CONTEXT_LINES, diffCounts, diffRows, permissionDiffRows, type DiffRow } from "./line-diff.ts";

const marks = (rows: readonly DiffRow[]) => rows.map((row) => (row.tone === "skip" ? `~${row.count}` : `${{ context: " ", add: "+", remove: "-" }[row.tone]}${row.text}`));

test("a changed line is removed then added between its unchanged neighbors", () => {
  assert.deepEqual(marks(diffRows("a\nb\nc\n", "a\nB\nc\n")), [" a", "-b", "+B", " c"]);
});

test("a new file is all additions", () => {
  assert.deepEqual(marks(diffRows(null, "one\ntwo")), ["+one", "+two"]);
  assert.deepEqual(marks(diffRows("", "one\n")), ["+one"]);
});

test("an emptied file is all removals", () => {
  assert.deepEqual(marks(diffRows("one\ntwo\n", "")), ["-one", "-two"]);
});

test("identical text has no rows", () => {
  assert.deepEqual(diffRows("same\ntext\n", "same\ntext\n"), []);
  assert.deepEqual(diffRows(null, ""), []);
});

test("lines are aligned, so an insertion does not mark what follows it", () => {
  assert.deepEqual(marks(diffRows("a\nb\nc", "a\nnew\nb\nc")), [" a", "+new", " b", " c"]);
  assert.deepEqual(marks(diffRows("a\nb\nc\nd", "a\nc\nd\ne")), [" a", "-b", " c", " d", "+e"]);
});

test("unchanged runs away from a change are counted, not listed", () => {
  const before = Array.from({ length: 20 }, (_, index) => `line ${index}`);
  const after = before.map((line, index) => (index === 10 ? "changed" : line));
  const rows = diffRows(before.join("\n"), after.join("\n"));
  assert.deepEqual(marks(rows), ["~7", " line 7", " line 8", " line 9", "-line 10", "+changed", " line 11", " line 12", " line 13", "~6"]);
  assert.equal(rows.filter((row) => row.tone === "context").length, 2 * DIFF_CONTEXT_LINES);
});

test("carriage returns from a Windows file are not part of a line", () => {
  assert.deepEqual(marks(diffRows("a\r\nb\r\n", "a\r\nc\r\n")), [" a", "-b", "+c"]);
});

test("a change too large to align is shown as removed then added", () => {
  const before = Array.from({ length: 700 }, (_, index) => `old ${index}`).join("\n");
  const after = Array.from({ length: 700 }, (_, index) => `new ${index}`).join("\n");
  const rows = diffRows(before, after);
  assert.deepEqual(diffCounts(rows), { added: 700, removed: 700 });
  assert.equal(rows[0].tone, "remove");
  assert.equal(rows.at(-1)?.tone, "add");
});

test("diffCounts counts added and removed lines only", () => {
  assert.deepEqual(diffCounts(diffRows("a\nb\nc", "a\nB\nc\nd")), { added: 2, removed: 1 });
});

test("an empty write with unknown prior content does not claim creation", () => {
  assert.deepEqual(marks(permissionDiffRows(null, "")), ["+Write empty file"]);
  assert.deepEqual(permissionDiffRows("", ""), []);
  assert.deepEqual(permissionDiffRows(null, null), []);
  assert.deepEqual(marks(permissionDiffRows("x", "")), ['-"x"']);
});

test("a permission diff keeps every unchanged line around an edit", () => {
  const before = Array.from({ length: 60 }, (_, index) => String(index));
  const after = [...before, "extra"];

  const rows = permissionDiffRows(before.join("\n") + "\n", after.join("\n"));

  assert.equal(rows.length, 61);
  assert.ok(rows.slice(0, 60).every((row) => row.tone === "context"));
});

test("a permission diff distinguishes line endings and literal escapes", () => {
  for (const [before, after] of [["x", "x\n"], ["x\r\n", "x\n"], ["x\\n", "x\n"], ["x\n", "x\n\n"]]) {
    const rows = permissionDiffRows(before, after);
    assert.ok(rows.some((row) => row.tone === "add"), JSON.stringify([before, after]));
  }
});
