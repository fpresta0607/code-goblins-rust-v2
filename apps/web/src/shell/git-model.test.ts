import test from "node:test";
import assert from "node:assert/strict";
import {
  addedLines,
  diffRows,
  wholeFileLines,
  changeNote,
  changeRow,
  changeViews,
  deliveryRefusal,
  deliveryStep,
  fileDiffViews,
  gitRefusal,
  historyRow,
  isUnsettled,
  notesByLine,
  outcomeLine,
  parseDiff,
  parseStatus,
  reviewBoundary,
  type DeliveryGate,
  type Outcome,
} from "./git-model.ts";

const STATUS_CASES: readonly (readonly [string, ReturnType<typeof parseStatus>])[] = [
  [" M src/main.rs", [{ path: "src/main.rs", previousPath: null, status: "modified" }]],
  ["M  src/main.rs", [{ path: "src/main.rs", previousPath: null, status: "modified" }]],
  ["A  src/new.rs", [{ path: "src/new.rs", previousPath: null, status: "added" }]],
  [" D old.rs", [{ path: "old.rs", previousPath: null, status: "deleted" }]],
  ["MD gone.rs", [{ path: "gone.rs", previousPath: null, status: "deleted" }]],
  ["R  old name.rs -> new name.rs", [{ path: "new name.rs", previousPath: "old name.rs", status: "renamed" }]],
  ['?? "caf\\303\\251 notes.md"', [{ path: "café notes.md", previousPath: null, status: "untracked" }]],
  ['R  "a\\"b.rs" -> "tab\\there.rs"', [{ path: "tab\there.rs", previousPath: 'a"b.rs', status: "renamed" }]],
  ["UU merge.rs", [{ path: "merge.rs", previousPath: null, status: "conflicted" }]],
  ["AA both.rs", [{ path: "both.rs", previousPath: null, status: "conflicted" }]],
  ["?? notes/", [{ path: "notes/", previousPath: null, status: "untracked" }]],
  ["!! ignored.log", []],
  ["", []],
  [" M a.rs\n?? b.rs\n", [
    { path: "a.rs", previousPath: null, status: "modified" },
    { path: "b.rs", previousPath: null, status: "untracked" },
  ]],
];

for (const [summary, expected] of STATUS_CASES) {
  test(`the status line ${JSON.stringify(summary)} reads as ${JSON.stringify(expected.map((entry) => entry.status))}`, () => {
    assert.deepEqual(parseStatus(summary), expected);
  });
}

const DIFF = [
  "diff --git a/src/main.rs b/src/main.rs",
  "index 1111111..2222222 100644",
  "--- a/src/main.rs",
  "+++ b/src/main.rs",
  "@@ -1,3 +1,4 @@",
  " fn main() {",
  "-    old();",
  "+    workspace();",
  "+    ready();",
  " }",
  "@@ -10,2 +11,2 @@ fn helper() {",
  "--- a comment line that starts with dashes",
  "+++ a line that starts with pluses",
  " }",
  "\\ No newline at end of file",
  "diff --git a/docs/logo.png b/docs/logo.png",
  "new file mode 100644",
  "index 0000000..3333333",
  "Binary files /dev/null and b/docs/logo.png differ",
  "diff --git a/old name.rs b/new name.rs",
  "similarity index 100%",
  "rename from old name.rs",
  "rename to new name.rs",
  "diff --git a/gone.rs b/gone.rs",
  "deleted file mode 100644",
  "index 4444444..0000000",
  "--- a/gone.rs",
  "+++ /dev/null",
  "@@ -1 +0,0 @@",
  "-bye",
  "diff --git a/with space.rs b/with space.rs",
  "index 5555555..6666666 100644",
  "--- a/with space.rs\t",
  "+++ b/with space.rs\t",
  "@@ -1 +1 @@",
  "-a",
  "+b",
].join("\n");

test("a diff splits into one part per file, each with its lines, numbers and counts", () => {
  const files = parseDiff(DIFF);
  assert.deepEqual(
    files.map(({ path, previousPath, status, isBinary, added, removed }) => ({ path, previousPath, status, isBinary, added, removed })),
    [
      { path: "src/main.rs", previousPath: null, status: "modified", isBinary: false, added: 3, removed: 2 },
      { path: "docs/logo.png", previousPath: null, status: "added", isBinary: true, added: 0, removed: 0 },
      { path: "new name.rs", previousPath: "old name.rs", status: "renamed", isBinary: false, added: 0, removed: 0 },
      { path: "gone.rs", previousPath: null, status: "deleted", isBinary: false, added: 0, removed: 1 },
      { path: "with space.rs", previousPath: null, status: "modified", isBinary: false, added: 1, removed: 1 },
    ],
  );
  assert.deepEqual(files[0].lines, [
    { tone: "context", text: "fn main() {", oldLine: 1, newLine: 1 },
    { tone: "remove", text: "    old();", oldLine: 2, newLine: null },
    { tone: "add", text: "    workspace();", oldLine: null, newLine: 2 },
    { tone: "add", text: "    ready();", oldLine: null, newLine: 3 },
    { tone: "context", text: "}", oldLine: 3, newLine: 4 },
    { tone: "skip", count: 6 },
    { tone: "remove", text: "-- a comment line that starts with dashes", oldLine: 10, newLine: null },
    { tone: "add", text: "++ a line that starts with pluses", oldLine: null, newLine: 11 },
    { tone: "context", text: "}", oldLine: 11, newLine: 12 },
  ]);
});

test("an empty diff has no files", () => {
  assert.deepEqual(parseDiff(""), []);
});

test("each change carries the counts its diff reports, and a new file its own words", () => {
  const views = changeViews(parseStatus(" M src/main.rs\n?? notes.md\nR  old name.rs -> new name.rs"), parseDiff(DIFF));
  assert.deepEqual(
    views.map(({ path, letter, word, added, removed }) => ({ path, letter, word, added, removed })),
    [
      { path: "src/main.rs", letter: "M", word: "modified", added: 3, removed: 2 },
      { path: "notes.md", letter: "N", word: "new file", added: undefined, removed: undefined },
      { path: "new name.rs", letter: "R", word: "renamed", added: 0, removed: 0 },
      { path: "docs/logo.png", letter: "A", word: "added", added: undefined, removed: undefined },
      { path: "gone.rs", letter: "D", word: "deleted", added: 0, removed: 1 },
      { path: "with space.rs", letter: "M", word: "modified", added: 1, removed: 1 },
    ],
  );
});

test("a change row names the file, its folder, its letter and how it reads", () => {
  const [modified, folder] = changeViews(parseStatus(" M src/auth/session.rs\n?? notes/"), []);
  assert.deepEqual(changeRow(modified), { path: "src/auth/session.rs", name: "session.rs", folder: "src/auth", letter: "M", word: "modified", tone: "change", added: undefined, removed: undefined });
  assert.deepEqual(changeRow(folder), { path: "notes/", name: "notes/", folder: "", letter: "N", word: "new file", tone: "add", added: undefined, removed: undefined });
});

test("Git labels escape hidden characters without changing the path used for file operations", () => {
  const path = "src\u2066/café\u{e0100}.rs";
  const [change] = changeViews([{ path, previousPath: "old\u200d.rs", status: "renamed" }], []);
  const row = changeRow(change);
  assert.equal(row.path, path);
  assert.equal(row.folder, "src\\u{2066}");
  assert.equal(row.name, "café\\u{e0100}.rs");
  assert.equal(changeNote(change), "Renamed from old\\u{200d}.rs");
});

test("a new file's content reads as added lines numbered from one", () => {
  assert.deepEqual(addedLines("one\r\ntwo\n"), [
    { tone: "add", text: "one", oldLine: null, newLine: 1 },
    { tone: "add", text: "two", oldLine: null, newLine: 2 },
  ]);
  assert.deepEqual(addedLines(""), []);
});

test("a change without lines to show says why in one line", () => {
  const [modified, logo, renamed, gone] = parseDiff(DIFF).map((diff) => ({ ...diff, diff }));
  assert.equal(changeNote(modified), null);
  assert.equal(changeNote(logo), "Binary file");
  assert.equal(changeNote(renamed), "Renamed from old name.rs");
  assert.equal(changeNote(gone), null);
  assert.equal(changeNote({ path: "notes/", previousPath: null, status: "untracked", diff: null }), "New folder");
  assert.equal(changeNote({ path: "notes.md", previousPath: null, status: "untracked", diff: null }), null);
  assert.equal(changeNote({ path: "mode.sh", previousPath: null, status: "modified", diff: null }), "No line changes");
  assert.deepEqual(
    fileDiffViews(parseDiff(DIFF)).map((view) => [view.path, view.note]),
    [["src/main.rs", null], ["docs/logo.png", "Binary file"], ["new name.rs", "Renamed from old name.rs"], ["gone.rs", null], ["with space.rs", null]],
  );
});

const GIT_REFUSAL_CASES: readonly (readonly [string, string | null])[] = [
  ["command failed: fatal: not a git repository (or any of the parent directories): .git", "Not a Git repository"],
  ["tool output exceeded its bounded limit", "Too many changes to show"],
  ["project not found", null],
];

for (const [message, words] of GIT_REFUSAL_CASES) {
  test(`the engine's ${JSON.stringify(message)} reads ${JSON.stringify(words)}`, () => {
    assert.equal(gitRefusal(message), words);
  });
}

const DELIVERY_REFUSAL_CASES: readonly (readonly [string, string])[] = [
  ["verification receipt is stale; files or HEAD changed", "Changed since it was checked"],
  ["use a task branch for the commit", "Choose a branch other than the default"],
  ["target branch already exists; select it explicitly before committing", "That branch already exists"],
  ["commit the verified changes and run verification again before shipping", "Commit the changes first"],
  ["wait for project sessions to finish or use an isolated worktree before verification/shipping", "A goblin is still working here"],
  ["the remote rejected the push", "the remote rejected the push"],
];

for (const [message, words] of DELIVERY_REFUSAL_CASES) {
  test(`a refused delivery ${JSON.stringify(message)} reads ${JSON.stringify(words)}`, () => {
    assert.equal(deliveryRefusal(message), words);
  });
}

test("a history row shows the short commit, who made it and how long ago", () => {
  const commit = { id: "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20", subject: "Fix the login refresh", author: "Ada Example", committed_at_ms: 0 };
  assert.deepEqual(historyRow(commit, 2 * 3_600_000, []), { id: commit.id, subject: "Fix the login refresh", shortId: "4f2a91c", author: "Ada Example", age: "2h ago" });
  assert.equal(historyRow({ ...commit, subject: "" }, 0, []).subject, "No message");
  assert.equal(historyRow(commit, 0, []).age, "just now");
});

const AUTHOR_CASES: readonly { name: string; chatId: string | null; chats: readonly { id: string; name?: string | null }[]; author: string }[] = [
  { name: "a commit a named goblin made shows the goblin's name", chatId: "fix-chat", chats: [{ id: "fix-chat", name: "Pip" }], author: "Pip" },
  { name: "a commit whose goblin has no name yet shows the author", chatId: "fix-chat", chats: [{ id: "fix-chat", name: null }], author: "goblins-bot" },
  { name: "a commit whose goblin is gone shows the author", chatId: "gone-chat", chats: [{ id: "fix-chat", name: "Pip" }], author: "goblins-bot" },
  { name: "a commit no goblin made shows the author", chatId: null, chats: [{ id: "fix-chat", name: "Pip" }], author: "goblins-bot" },
];

for (const { name, chatId, chats, author } of AUTHOR_CASES) {
  test(name, () => {
    const commit = { id: "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20", subject: "Fix", author: "goblins-bot", chat_id: chatId, committed_at_ms: 0 };
    assert.equal(historyRow(commit, 0, chats).author, author);
  });
}

const HEAD = "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20";
const OLD_HEAD = "1111111aaaaaaa";
const passed = (id: string, head: string | null, updated_at_ms = 1, status = "passed"): DeliveryGate => ({ id, status, head, verified_fingerprint: "tree", updated_at_ms });
const on = (branch: string | null) => ({ head: HEAD, branch });

const STEP_CASES: readonly { name: string; step: ReturnType<typeof deliveryStep>; args: Parameters<typeof deliveryStep> }[] = [
  { name: "changes checked on this commit can be committed on the branch", args: [on("fix/login"), true, [passed("old", HEAD, 1), passed("new", HEAD, 2)], null, null], step: { kind: "commit", gateId: "new", fingerprint: "tree", branch: "fix/login" } },
  { name: "changes on a detached worktree need a branch named for the commit", args: [on(null), true, [passed("g", HEAD)], null, null], step: { kind: "commit", gateId: "g", fingerprint: "tree", branch: null } },
  { name: "changes on the default branch need another branch", args: [on("main"), true, [passed("g", HEAD)], null, null], step: { kind: "commit", gateId: "g", fingerprint: "tree", branch: null } },
  { name: "a check on an earlier commit allows nothing", args: [on("fix/login"), true, [passed("g", OLD_HEAD)], null, null], step: null },
  { name: "a check that failed allows nothing", args: [on("fix/login"), true, [passed("g", HEAD, 1, "failed")], null, null], step: null },
  { name: "a check made stale allows nothing", args: [on("fix/login"), true, [passed("g", HEAD, 1, "stale")], null, null], step: null },
  { name: "no checks allow nothing", args: [on("fix/login"), true, [], null, null], step: null },
  { name: "a clean checked branch can ship", args: [on("fix/login"), false, [passed("g", HEAD)], null, null], step: { kind: "ship", gateId: "g", branch: "fix/login" } },
  { name: "a clean default branch never ships", args: [on("master"), false, [passed("g", HEAD)], null, null], step: null },
  { name: "a clean detached worktree never ships", args: [on(null), false, [passed("g", HEAD)], null, null], step: null },
  { name: "a pull request opened for this commit can merge", args: [on("fix/login"), false, [passed("g", HEAD)], { kind: "ship", operationId: "s", state: "created", head: HEAD, url: "https://example.org/pull/1", error: null }, null], step: { kind: "merge", gateId: "g", shipOperationId: "s", head: HEAD } },
  { name: "a pull request for another commit does not merge", args: [on("fix/login"), false, [passed("g", HEAD)], { kind: "ship", operationId: "s", state: "created", head: OLD_HEAD, url: "https://example.org/pull/1", error: null }, null], step: { kind: "ship", gateId: "g", branch: "fix/login" } },
  { name: "a merged pull request offers nothing more", args: [on("fix/login"), false, [passed("g", HEAD)], { kind: "ship", operationId: "s", state: "created", head: HEAD, url: "https://example.org/pull/1", error: null }, { kind: "merge", state: "merged", head: HEAD, error: null }], step: null },
];

for (const { name, step, args } of STEP_CASES) {
  test(name, () => {
    assert.deepEqual(deliveryStep(...args), step);
  });
}

const OUTCOME_CASES: readonly (readonly [Outcome, ReturnType<typeof outcomeLine>, boolean])[] = [
  [{ kind: "commit", state: "committed", branch: "fix/login", head: HEAD, error: null }, { text: "Committed on fix/login", tone: "muted", url: null }, false],
  [{ kind: "commit", state: "uncertain", branch: "fix/login", head: null, error: "commit stopped" }, { text: "Commit outcome unknown", tone: "danger", url: null }, true],
  [{ kind: "ship", operationId: "s", state: "created", head: HEAD, url: "https://example.org/pull/1", error: null }, { text: "Pull request opened", tone: "muted", url: "https://example.org/pull/1" }, false],
  [{ kind: "ship", operationId: "s", state: "failed", head: HEAD, url: null, error: "push rejected" }, { text: "Not shipped: push rejected", tone: "danger", url: null }, false],
  [{ kind: "ship", operationId: "s", state: "uncertain", head: HEAD, url: null, error: "stopped" }, { text: "Ship outcome unknown", tone: "danger", url: null }, true],
  [{ kind: "merge", state: "merged", head: HEAD, error: null }, { text: "Merged", tone: "muted", url: null }, false],
  [{ kind: "merge", state: "requested", head: HEAD, error: null }, { text: "Merge requested", tone: "muted", url: null }, false],
  [{ kind: "merge", state: "head_changed", head: HEAD, error: "changed" }, { text: "Changed since it was checked", tone: "danger", url: null }, false],
  [{ kind: "merge", state: "pending", head: HEAD, error: null }, { text: "Merge outcome unknown", tone: "danger", url: null }, true],
];

for (const [outcome, line, isUnknown] of OUTCOME_CASES) {
  test(`a ${outcome.kind} that is ${outcome.state} reads ${JSON.stringify(line.text)}`, () => {
    assert.deepEqual(outcomeLine(outcome), line);
    assert.equal(isUnsettled(outcome), isUnknown);
  });
}

const BOUNDARY_CASES: readonly (readonly [boolean, boolean, string | null])[] = [
  [false, false, "Editing and notes are not reported yet"],
  [false, true, "Editing is not reported yet"],
  [true, false, "Notes are not reported yet"],
  [true, true, null],
];

for (const [isEditingServed, areNotesServed, line] of BOUNDARY_CASES) {
  test(`editing ${isEditingServed ? "served" : "unserved"} and notes ${areNotesServed ? "served" : "unserved"} read ${JSON.stringify(line)}`, () => {
    assert.equal(reviewBoundary(isEditingServed, areNotesServed), line);
  });
}

test("notes gather under the line they were left on, for one file only", () => {
  const note = (id: string, path: string, line: number) => ({ id, path, line, text: id, head: HEAD, created_at_ms: 1 });
  const byLine = notesByLine([note("a", "src/main.rs", 2), note("b", "src/main.rs", 2), note("c", "src/main.rs", 4), note("d", "other.rs", 2)], "src/main.rs");
  assert.deepEqual([...byLine].map(([line, notes]) => [line, notes.map((item) => item.id)]), [
    [2, ["a", "b"]],
    [4, ["c"]],
  ]);
});

test("split rows align replacements, gaps, unmatched lines and context", () => {
  const rows = diffRows(parseDiff(DIFF)[0].lines, true);
  assert.deepEqual(rows.map(({ before, after, skipped }) => [before?.oldLine, after?.newLine, skipped]), [
    [1, 1, undefined], [2, 2, undefined], [undefined, 3, undefined], [3, 4, undefined],
    [undefined, undefined, 6], [10, 11, undefined], [11, 12, undefined],
  ]);
  assert.deepEqual(diffRows(parseDiff(DIFF)[3].lines, true).map((row) => row.after), [undefined]);
});

test("whole files include unchanged ends and mark only matching new lines", () => {
  const diff = parseDiff("diff --git a/x b/x\n@@ -2 +2 @@\n-old\n+new\n")[0].lines;
  const lines = wholeFileLines("first\r\nnew\r\nlast", diff);
  assert.deepEqual(lines.map((line) => line.tone), ["context", "add", "context"]);
  assert.deepEqual(wholeFileLines("", []), []);
  assert.throws(() => wholeFileLines("first\nother", diff), /File changed/);
  assert.throws(() => wholeFileLines("first", diff), /File changed/);
});
