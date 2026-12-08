export type DiffRow = { tone: "context" | "add" | "remove"; text: string } | { tone: "skip"; count: number };

// Unchanged lines kept on each side of a change.
export const DIFF_CONTEXT_LINES = 3;
// Past this many cell comparisons the changed middle is shown as removed then added, not aligned.
const MAX_ALIGN_CELLS = 400_000;

type Line = { tone: "context" | "add" | "remove"; text: string };

function splitLines(text: string): string[] {
  if (text === "") return [];
  const lines = text.split("\n");
  if (lines.at(-1) === "") lines.pop();
  return lines.map((line) => (line.endsWith("\r") ? line.slice(0, -1) : line));
}

/** Aligns two runs of lines by their longest common subsequence. */
function alignMiddle(before: readonly string[], after: readonly string[]): Line[] {
  if (before.length * after.length > MAX_ALIGN_CELLS) {
    return [...before.map((text): Line => ({ tone: "remove", text })), ...after.map((text): Line => ({ tone: "add", text }))];
  }
  const width = after.length + 1;
  const lengths = new Uint32Array((before.length + 1) * width);
  for (let row = before.length - 1; row >= 0; row--) {
    for (let column = after.length - 1; column >= 0; column--) {
      lengths[row * width + column] =
        before[row] === after[column] ? lengths[(row + 1) * width + column + 1] + 1 : Math.max(lengths[(row + 1) * width + column], lengths[row * width + column + 1]);
    }
  }
  const lines: Line[] = [];
  let row = 0;
  let column = 0;
  while (row < before.length && column < after.length) {
    if (before[row] === after[column]) {
      lines.push({ tone: "context", text: before[row] });
      row++;
      column++;
    } else if (lengths[(row + 1) * width + column] >= lengths[row * width + column + 1]) {
      lines.push({ tone: "remove", text: before[row++] });
    } else {
      lines.push({ tone: "add", text: after[column++] });
    }
  }
  while (row < before.length) lines.push({ tone: "remove", text: before[row++] });
  while (column < after.length) lines.push({ tone: "add", text: after[column++] });
  return lines;
}

/** Keeps the changes with a few unchanged lines around them, and counts the unchanged runs it leaves out. */
function foldUnchanged(lines: readonly Line[]): DiffRow[] {
  const isKept = lines.map(() => false);
  lines.forEach((line, index) => {
    if (line.tone === "context") return;
    for (let near = Math.max(0, index - DIFF_CONTEXT_LINES); near <= Math.min(lines.length - 1, index + DIFF_CONTEXT_LINES); near++) isKept[near] = true;
  });
  const rows: DiffRow[] = [];
  let skipped = 0;
  lines.forEach((line, index) => {
    if (!isKept[index]) {
      skipped++;
      return;
    }
    if (skipped > 0) rows.push({ tone: "skip", count: skipped });
    skipped = 0;
    rows.push(line);
  });
  if (skipped > 0 && rows.length > 0) rows.push({ tone: "skip", count: skipped });
  return rows;
}

/** An edit as the rows of a diff: what a file held before and after, line by line. A new file is all additions. */
export function diffRows(oldText: string | null, newText: string): DiffRow[] {
  const before = splitLines(oldText ?? "");
  const after = splitLines(newText);
  let start = 0;
  while (start < before.length && start < after.length && before[start] === after[start]) start++;
  let end = 0;
  while (end < before.length - start && end < after.length - start && before[before.length - 1 - end] === after[after.length - 1 - end]) end++;
  const context = (text: string): Line => ({ tone: "context", text });
  return foldUnchanged([
    ...before.slice(0, start).map(context),
    ...alignMiddle(before.slice(start, before.length - end), after.slice(start, after.length - end)),
    ...before.slice(before.length - end).map(context),
  ]);
}

export function diffCounts(rows: readonly DiffRow[]): { added: number; removed: number } {
  return { added: rows.filter((row) => row.tone === "add").length, removed: rows.filter((row) => row.tone === "remove").length };
}
