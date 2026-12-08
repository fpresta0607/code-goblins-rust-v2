export type RecallDirection = "older" | "newer";
export type Caret = { start: number; end: number };
export type RecallWalk = { index: number; unsent: string; shown: string };
export type RecallStep = { draft: string; walk: RecallWalk | null };

function isOnFirstLine(text: string, caret: Caret): boolean {
  return caret.start === caret.end && !text.slice(0, caret.start).includes("\n");
}

function isOnLastLine(text: string, caret: Caret): boolean {
  return caret.start === caret.end && !text.slice(caret.end).includes("\n");
}

function show(history: readonly string[], index: number, unsent: string): RecallStep {
  return { draft: history[index], walk: { index, unsent, shown: history[index] } };
}

export function recall(history: readonly string[], walk: RecallWalk | null, draft: string, caret: Caret, direction: RecallDirection): RecallStep | null {
  const current = walk?.shown === draft ? walk : null;
  if (direction === "older") {
    const index = (current?.index ?? history.length) - 1;
    if (index < 0 || !isOnFirstLine(draft, caret)) return null;
    return show(history, index, current?.unsent ?? draft);
  }
  if (!current || !isOnLastLine(draft, caret)) return null;
  if (current.index === history.length - 1) return { draft: current.unsent, walk: null };
  return show(history, current.index + 1, current.unsent);
}
