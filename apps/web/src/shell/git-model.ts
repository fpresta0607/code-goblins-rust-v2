import { formatAge } from "../decision-queue.ts";
import type { ChangeRowView, DiffLine, FileDiffView, HistoryRowView } from "../ui/git/git-types";
import { baseName, folderOf } from "./files-model.ts";

export type ChangeStatus = "modified" | "added" | "deleted" | "renamed" | "copied" | "type-changed" | "conflicted" | "untracked";
export type StatusEntry = { path: string; previousPath: string | null; status: ChangeStatus };
export type FileDiff = StatusEntry & { isBinary: boolean; lines: DiffLine[]; added: number; removed: number };
export type ChangeView = StatusEntry & { letter: string; word: string; added?: number; removed?: number; diff: FileDiff | null };

export type DeliveryGate = { id: string; status: string; head: string | null; verified_fingerprint: string | null; updated_at_ms: number };
export type Outcome =
  | { kind: "commit"; state: string; branch: string; head: string | null; error: string | null }
  | { kind: "ship"; operationId: string; state: string; head: string; url: string | null; error: string | null }
  | { kind: "merge"; state: string; head: string; error: string | null };
export type ShipOutcome = Extract<Outcome, { kind: "ship" }>;
export type MergeOutcome = Extract<Outcome, { kind: "merge" }>;
export type DeliveryStep =
  | { kind: "commit"; gateId: string; fingerprint: string; branch: string | null }
  | { kind: "ship"; gateId: string; branch: string }
  | { kind: "merge"; gateId: string; shipOperationId: string; head: string }
  | null;
export type Note = { id: string; path: string; line: number; end_line?: number; text: string; head: string | null; created_at_ms: number };

const STATUS_LETTERS: Readonly<Record<ChangeStatus, string>> = {
  modified: "M",
  added: "A",
  deleted: "D",
  renamed: "R",
  copied: "C",
  "type-changed": "T",
  conflicted: "U",
  untracked: "N",
};
const STATUS_WORDS: Readonly<Record<ChangeStatus, string>> = {
  modified: "modified",
  added: "added",
  deleted: "deleted",
  renamed: "renamed",
  copied: "copied",
  "type-changed": "type changed",
  conflicted: "conflict",
  untracked: "new file",
};
const STATUS_TONES: Readonly<Record<ChangeStatus, ChangeRowView["tone"]>> = {
  modified: "change",
  added: "add",
  deleted: "remove",
  renamed: "change",
  copied: "add",
  "type-changed": "change",
  conflicted: "remove",
  untracked: "add",
};
const GIT_REFUSALS: readonly (readonly [string, string])[] = [
  ["not a git repository", "Not a Git repository"],
  ["tool output exceeded its bounded limit", "Too many changes to show"],
];
const DELIVERY_REFUSALS: readonly (readonly [string, string])[] = [
  ["verification receipt is stale", "Changed since it was checked"],
  ["use a task branch", "Choose a branch other than the default"],
  ["shipping requires a task branch", "Choose a branch other than the default"],
  ["target branch already exists", "That branch already exists"],
  ["commit the verified changes", "Commit the changes first"],
  ["wait for project sessions to finish", "A goblin is still working here"],
];
const DEFAULT_BRANCHES: readonly string[] = ["main", "master"];
const UNSETTLED_STATES: readonly string[] = ["pending", "uncertain"];
const ESCAPED_BYTES: Readonly<Record<string, number>> = { a: 7, b: 8, t: 9, n: 10, v: 11, f: 12, r: 13, '"': 34, "\\": 92 };
const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;

function readQuoted(text: string, start: number): { path: string; end: number } {
  const bytes: number[] = [];
  const encoder = new TextEncoder();
  let index = start + 1;
  while (index < text.length && text[index] !== '"') {
    if (text[index] === "\\" && /[0-7]/.test(text[index + 1] ?? "")) {
      bytes.push(parseInt(text.slice(index + 1, index + 4), 8));
      index += 4;
    } else if (text[index] === "\\") {
      const escaped = text[index + 1] ?? "";
      bytes.push(ESCAPED_BYTES[escaped] ?? escaped.charCodeAt(0));
      index += 2;
    } else {
      const character = String.fromCodePoint(text.codePointAt(index) ?? 0);
      bytes.push(...encoder.encode(character));
      index += character.length;
    }
  }
  return { path: new TextDecoder().decode(new Uint8Array(bytes)), end: index + 1 };
}

function readPath(text: string): string {
  const trimmed = text.endsWith("\t") ? text.slice(0, -1) : text;
  return trimmed.startsWith('"') ? readQuoted(trimmed, 0).path : trimmed;
}

function readRename(text: string): { previousPath: string; path: string } {
  if (text.startsWith('"')) {
    const first = readQuoted(text, 0);
    return { previousPath: first.path, path: readPath(text.slice(first.end + 4)) };
  }
  const arrow = text.indexOf(" -> ");
  return { previousPath: text.slice(0, arrow), path: readPath(text.slice(arrow + 4)) };
}

function statusOf(index: string, worktree: string): ChangeStatus | null {
  const codes = index + worktree;
  if (codes === "??") return "untracked";
  if (codes === "!!") return null;
  if (codes.includes("U") || codes === "AA" || codes === "DD") return "conflicted";
  if (codes.includes("D")) return "deleted";
  if (codes.includes("R")) return "renamed";
  if (codes.includes("C")) return "copied";
  if (codes.includes("A")) return "added";
  if (codes.includes("T")) return "type-changed";
  return "modified";
}

export function parseStatus(summary: string): StatusEntry[] {
  return summary.split("\n").flatMap((line): StatusEntry[] => {
    if (line.length < 4) return [];
    const status = statusOf(line[0], line[1]);
    if (!status) return [];
    const rest = line.slice(3);
    if (status === "renamed" || status === "copied") return [{ ...readRename(rest), status }];
    return [{ path: readPath(rest), previousPath: null, status }];
  });
}

function stripSide(path: string): string {
  return path.startsWith("a/") || path.startsWith("b/") ? path.slice(2) : path;
}

function headerPath(rest: string): string | null {
  if (rest.startsWith('"')) return stripSide(readQuoted(rest, 0).path);
  const length = (rest.length - 5) / 2;
  if (!Number.isInteger(length) || length < 1) return null;
  const path = rest.slice(2, 2 + length);
  return rest === `a/${path} b/${path}` ? path : null;
}

function newFile(header: string): FileDiff {
  return { path: headerPath(header) ?? "", previousPath: null, status: "modified", isBinary: false, lines: [], added: 0, removed: 0 };
}

export function parseDiff(diff: string): FileDiff[] {
  const files: FileDiff[] = [];
  let file: FileDiff | null = null;
  let oldLeft = 0;
  let newLeft = 0;
  let oldLine = 0;
  let newLine = 0;
  for (const line of diff.split("\n")) {
    if (file && (oldLeft > 0 || newLeft > 0)) {
      const text = line.slice(1);
      if (line.startsWith("+")) {
        file.lines.push({ tone: "add", text, oldLine: null, newLine: newLine++ });
        file.added++;
        newLeft--;
      } else if (line.startsWith("-")) {
        file.lines.push({ tone: "remove", text, oldLine: oldLine++, newLine: null });
        file.removed++;
        oldLeft--;
      } else if (!line.startsWith("\\")) {
        file.lines.push({ tone: "context", text, oldLine: oldLine++, newLine: newLine++ });
        oldLeft--;
        newLeft--;
      }
      continue;
    }
    if (line.startsWith("diff --git ")) {
      file = newFile(line.slice("diff --git ".length));
      files.push(file);
      oldLine = 1;
      continue;
    }
    if (!file) continue;
    const hunk = HUNK.exec(line);
    if (hunk) {
      const oldStart = Number(hunk[1]);
      const gap = oldStart - oldLine;
      if (gap > 0 && oldStart > 0) file.lines.push({ tone: "skip", count: gap });
      oldLine = oldStart;
      newLine = Number(hunk[3]);
      oldLeft = hunk[2] === undefined ? 1 : Number(hunk[2]);
      newLeft = hunk[4] === undefined ? 1 : Number(hunk[4]);
    } else if (line.startsWith("new file mode")) file.status = "added";
    else if (line.startsWith("deleted file mode")) file.status = "deleted";
    else if (line.startsWith("rename from ") || line.startsWith("copy from ")) file.previousPath = readPath(line.slice(line.indexOf(" from ") + 6));
    else if (line.startsWith("rename to ") || line.startsWith("copy to ")) {
      file.path = readPath(line.slice(line.indexOf(" to ") + 4));
      file.status = line.startsWith("rename") ? "renamed" : "copied";
    } else if (line.startsWith("Binary files ")) file.isBinary = true;
    else if (line.startsWith("+++ ") && !line.startsWith("+++ /dev/null")) file.path = stripSide(readPath(line.slice(4)));
    else if (line.startsWith("--- ") && !line.startsWith("--- /dev/null") && file.path === "") file.path = stripSide(readPath(line.slice(4)));
  }
  return files;
}

function viewOf(entry: StatusEntry, diff: FileDiff | null): ChangeView {
  const counts = diff && !diff.isBinary ? { added: diff.added, removed: diff.removed } : {};
  return { ...entry, letter: STATUS_LETTERS[entry.status], word: STATUS_WORDS[entry.status], ...counts, diff };
}

export function changeViews(entries: readonly StatusEntry[], diffs: readonly FileDiff[]): ChangeView[] {
  const listed = new Set(entries.map((entry) => entry.path));
  return [
    ...entries.map((entry) => viewOf(entry, diffs.find((diff) => diff.path === entry.path) ?? null)),
    ...diffs.filter((diff) => !listed.has(diff.path)).map((diff) => viewOf({ path: diff.path, previousPath: diff.previousPath, status: diff.status }, diff)),
  ];
}

export function displayGitPath(path: string): string {
  return path.replace(/[\p{Cc}\p{Cf}\p{Default_Ignorable_Code_Point}\p{Zl}\p{Zp}\u2800]/gu, (character) => `\\u{${character.codePointAt(0)?.toString(16)}}`);
}

export function changeRow(view: ChangeView): ChangeRowView {
  const isFolder = view.path.endsWith("/");
  const path = displayGitPath(isFolder ? view.path.slice(0, -1) : view.path);
  return {
    path: view.path,
    name: isFolder ? `${baseName(path)}/` : baseName(path),
    folder: folderOf(path),
    letter: view.letter,
    word: view.word,
    tone: STATUS_TONES[view.status],
    added: view.added,
    removed: view.removed,
  };
}

export function addedLines(content: string): Exclude<DiffLine, { tone: "skip" }>[] {
  if (content === "") return [];
  const lines = content.split("\n");
  if (content.endsWith("\n")) lines.pop();
  return lines.map((text, index) => ({ tone: "add", text: text.endsWith("\r") ? text.slice(0, -1) : text, oldLine: null, newLine: index + 1 }));
}

export function wholeFileLines(content: string, diff: readonly DiffLine[]): DiffLine[] {
  const lines = addedLines(content);
  for (const line of lines) line.tone = "context";
  for (const change of diff) {
    if (change.tone === "skip" || change.newLine === null) continue;
    const line = lines[change.newLine - 1];
    if (!line || line.text !== change.text.replace(/\r$/, "")) throw new Error("File changed since the diff");
    line.tone = change.tone;
  }
  return lines;
}

type CodeLine = Exclude<DiffLine, { tone: "skip" }>;
export type DiffRow = { before?: CodeLine; after?: CodeLine; skipped?: number };

export function diffRows(lines: readonly DiffLine[], isSplit: boolean): DiffRow[] {
  const rows: DiffRow[] = [];
  let pair = 0;
  for (const line of lines) {
    if (line.tone === "skip") rows.push({ skipped: line.count });
    else if (!isSplit) rows.push({ after: line });
    else if (line.tone === "context") rows.push({ before: line, after: line });
    else if (line.tone === "remove") {
      rows.push({ before: line });
      continue;
    } else if (pair < rows.length) {
      rows[pair++].after = line;
      continue;
    } else rows.push({ after: line });
    pair = rows.length;
  }
  return rows;
}

export function changeNote(view: Pick<ChangeView, "path" | "previousPath" | "status" | "diff">): string | null {
  if (view.path.endsWith("/")) return "New folder";
  if (view.diff?.isBinary) return "Binary file";
  if (view.status === "untracked") return null;
  if (view.diff && view.diff.lines.length > 0) return null;
  return view.previousPath ? `Renamed from ${displayGitPath(view.previousPath)}` : "No line changes";
}

export function fileDiffViews(diffs: readonly FileDiff[]): FileDiffView[] {
  return diffs.map((diff) => ({ path: diff.path, lines: diff.lines, note: changeNote({ ...diff, diff }) }));
}

export function gitRefusal(message: string): string | null {
  return GIT_REFUSALS.find(([phrase]) => message.includes(phrase))?.[1] ?? null;
}

export function deliveryRefusal(message: string): string {
  return DELIVERY_REFUSALS.find(([phrase]) => message.includes(phrase))?.[1] ?? message;
}

export function historyRow(
  commit: { id: string; subject: string; author: string; chat_id?: string | null; committed_at_ms: number },
  nowMs: number,
  chats: readonly { id: string; name?: string | null }[],
): HistoryRowView {
  const age = formatAge(commit.committed_at_ms, nowMs);
  const goblinName = commit.chat_id ? chats.find((chat) => chat.id === commit.chat_id)?.name : null;
  return { id: commit.id, subject: commit.subject || "No message", shortId: commit.id.slice(0, 7), author: goblinName || commit.author, age: age === "now" ? "just now" : `${age} ago` };
}

export function deliveryStep(
  changes: { head: string | null; branch: string | null },
  hasChanges: boolean,
  gates: readonly DeliveryGate[],
  ship: ShipOutcome | null,
  merge: MergeOutcome | null,
): DeliveryStep {
  const fresh = gates
    .filter((gate) => gate.status === "passed" && gate.verified_fingerprint !== null && gate.head !== null && gate.head === changes.head)
    .sort((a, b) => b.updated_at_ms - a.updated_at_ms)[0];
  if (!fresh?.verified_fingerprint) return null;
  const branch = changes.branch && !DEFAULT_BRANCHES.includes(changes.branch) ? changes.branch : null;
  if (hasChanges) return { kind: "commit", gateId: fresh.id, fingerprint: fresh.verified_fingerprint, branch };
  if (ship?.state === "created" && ship.head === changes.head) {
    return merge?.head === ship.head ? null : { kind: "merge", gateId: fresh.id, shipOperationId: ship.operationId, head: ship.head };
  }
  return branch ? { kind: "ship", gateId: fresh.id, branch } : null;
}

export function isUnsettled(outcome: Outcome): boolean {
  return UNSETTLED_STATES.includes(outcome.state);
}

export function outcomeLine(outcome: Outcome): { text: string; tone: "muted" | "danger"; url: string | null } {
  const line = (text: string, tone: "muted" | "danger" = "muted", url: string | null = null) => ({ text, tone, url });
  switch (outcome.kind) {
    case "commit":
      return outcome.state === "committed" ? line(`Committed on ${outcome.branch}`) : line("Commit outcome unknown", "danger");
    case "ship":
      if (outcome.state === "created") return line("Pull request opened", "muted", outcome.url);
      if (outcome.state === "failed") return line(`Not shipped: ${outcome.error ?? "refused"}`, "danger");
      return line("Ship outcome unknown", "danger");
    case "merge":
      if (outcome.state === "merged") return line("Merged");
      if (outcome.state === "requested") return line("Merge requested");
      if (outcome.state === "head_changed") return line("Changed since it was checked", "danger");
      return line("Merge outcome unknown", "danger");
  }
}

export function reviewBoundary(isEditingServed: boolean, areNotesServed: boolean): string | null {
  if (!isEditingServed && !areNotesServed) return "Editing and notes are not reported yet";
  if (!isEditingServed) return "Editing is not reported yet";
  if (!areNotesServed) return "Notes are not reported yet";
  return null;
}

export function notesByLine(notes: readonly Note[], path: string): Map<number, Note[]> {
  const byLine = new Map<number, Note[]>();
  for (const note of notes) {
    if (note.path === path) byLine.set(note.line, [...(byLine.get(note.line) ?? []), note]);
  }
  return byLine;
}
