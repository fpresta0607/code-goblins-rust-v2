import test from "node:test";
import assert from "node:assert/strict";
import { baseName, countOf, fileKind, fileListView, fileRefusal, folderEntries, folderOf, lineCount, projectFile, searchPaths, SEARCH_LIMIT, shownDetail } from "./files-model.ts";

const PATHS = ["README.md", "Cargo.toml", "src/main.rs", "src/auth/session.rs", "src/auth/token.rs", "docs/diagram.png", ".github/workflows/check.yml"];

test("the root lists folders first with how many files each holds, then its files", () => {
  assert.deepEqual(folderEntries(PATHS, ""), [
    { kind: "folder", name: ".github", path: ".github", fileCount: 1 },
    { kind: "folder", name: "docs", path: "docs", fileCount: 1 },
    { kind: "folder", name: "src", path: "src", fileCount: 3 },
    { kind: "file", name: "Cargo.toml", path: "Cargo.toml" },
    { kind: "file", name: "README.md", path: "README.md" },
  ]);
});

test("a folder lists only what is directly inside it", () => {
  assert.deepEqual(folderEntries(PATHS, "src"), [
    { kind: "folder", name: "auth", path: "src/auth", fileCount: 2 },
    { kind: "file", name: "main.rs", path: "src/main.rs" },
  ]);
});

test("a folder name that only starts like another folder is not inside it", () => {
  assert.deepEqual(folderEntries(["src/a.rs", "srcgen/b.rs"], "src"), [{ kind: "file", name: "a.rs", path: "src/a.rs" }]);
});

test("an empty project lists nothing", () => {
  assert.deepEqual(folderEntries([], ""), []);
});

const NAME_CASES: readonly (readonly [string, string, string])[] = [
  ["README.md", "README.md", ""],
  ["src/main.rs", "main.rs", "src"],
  ["src/auth/session.rs", "session.rs", "src/auth"],
];

for (const [path, name, folder] of NAME_CASES) {
  test(`${path} is ${name} in ${JSON.stringify(folder)}`, () => {
    assert.equal(baseName(path), name);
    assert.equal(folderOf(path), folder);
  });
}

test("a search puts names that start with the words first, then shorter paths", () => {
  assert.deepEqual(searchPaths(PATHS, "  SES ", SEARCH_LIMIT), { matches: ["src/auth/session.rs"], total: 1 });
  assert.deepEqual(searchPaths(PATHS, "auth", SEARCH_LIMIT), { matches: ["src/auth/token.rs", "src/auth/session.rs"], total: 2 });
  assert.deepEqual(searchPaths(PATHS, "r", 2).total, PATHS.filter((path) => path.toLowerCase().includes("r")).length);
  assert.equal(searchPaths(PATHS, "r", 2).matches.length, 2);
});

test("an empty search matches nothing", () => {
  assert.deepEqual(searchPaths(PATHS, "   ", SEARCH_LIMIT), { matches: [], total: 0 });
});

const KIND_CASES: readonly (readonly [string, ReturnType<typeof fileKind>])[] = [
  ["src/main.rs", { kind: "text" }],
  ["logo.svg", { kind: "text" }],
  ["Makefile", { kind: "text" }],
  ["docs/diagram.png", { kind: "picture" }],
  ["photo.JPEG", { kind: "picture" }],
  ["shot.jpg", { kind: "picture" }],
  ["manual.pdf", { kind: "other", name: "PDF document" }],
  ["release.zip", { kind: "other", name: "ZIP archive" }],
  ["intro.webp", { kind: "picture" }],
  ["docs/preview.GIF", { kind: "picture" }],
  ["font.woff2", { kind: "other", name: "Font" }],
];

for (const [path, kind] of KIND_CASES) {
  test(`${path} is read as ${JSON.stringify(kind)}`, () => {
    assert.deepEqual(fileKind(path), kind);
  });
}

const LINE_CASES: readonly (readonly [string, number])[] = [
  ["", 0],
  ["one", 1],
  ["one\n", 1],
  ["one\ntwo", 2],
  ["one\r\ntwo\r\n", 2],
  ["\n\n", 2],
];

for (const [content, count] of LINE_CASES) {
  test(`${JSON.stringify(content)} has ${count} lines`, () => {
    assert.equal(lineCount(content), count);
  });
}

test("counts read as words", () => {
  assert.equal(countOf(1, "line"), "1 line");
  assert.equal(countOf(12345, "line"), "12,345 lines");
  assert.equal(countOf(0, "file"), "0 files");
});

test("the list at the top names all files, counts each folder and marks pictures", () => {
  assert.deepEqual(fileListView({ paths: PATHS, isTruncated: true }, "", ""), {
    kind: "folder",
    label: "All files",
    up: null,
    rows: [
      { path: ".github", name: ".github", icon: "folder", hint: "1 file", isFolder: true },
      { path: "docs", name: "docs", icon: "folder", hint: "1 file", isFolder: true },
      { path: "src", name: "src", icon: "folder", hint: "3 files", isFolder: true },
      { path: "Cargo.toml", name: "Cargo.toml", icon: "file", isFolder: false },
      { path: "README.md", name: "README.md", icon: "file", isFolder: false },
    ],
    isTruncated: true,
  });
});

test("a folder leads back up to its parent, and a top folder back to all files", () => {
  const up = (folder: string) => {
    const view = fileListView({ paths: PATHS, isTruncated: false }, folder, "");
    return view.kind === "folder" ? [view.label, view.up] : null;
  };
  assert.deepEqual(up("src/auth"), ["src/auth", { title: "src", path: "src" }]);
  assert.deepEqual(up("docs"), ["docs", { title: "All files", path: "" }]);
});

test("a search lists matching files with their folders and how many more there are", () => {
  const view = fileListView({ paths: ["a/note-1.md", "note-2.md", "b/note-3.md"], isTruncated: false }, "a", "note");
  assert.equal(view.kind, "search");
  if (view.kind !== "search") return;
  assert.deepEqual(view.rows.map((row) => [row.name, row.folder]), [["note-2.md", undefined], ["note-1.md", "a"], ["note-3.md", "b"]]);
  assert.equal(view.moreCount, 0);
});

const DETAIL_CASES: readonly (readonly [string, Parameters<typeof shownDetail>[1], string | null])[] = [
  ["src/main.rs", { kind: "text", content: "a\nb\n" }, "2 lines"],
  ["docs/logo.png", { kind: "picture", url: "blob:x", width: 640, height: 480 }, "640 by 480"],
  ["manual.pdf", { kind: "note", text: "Not shown here" }, "PDF document"],
  ["big.log", { kind: "note", text: "Too large to show" }, null],
  ["src/main.rs", null, null],
];

for (const [path, shown, detail] of DETAIL_CASES) {
  test(`${path} shown as ${shown?.kind ?? "nothing"} is described as ${JSON.stringify(detail)}`, () => {
    assert.equal(shownDetail(path, shown), detail);
  });
}

const REFUSAL_CASES:readonly (readonly [string, string | null])[] = [
  ["file exceeds the preview size limit", "Too large to show"],
  ["image dimensions exceed the preview limit", "Too large to show"],
  ["file is binary", "Not text"],
  ["file is not UTF-8 text", "Not UTF-8 text"],
  ["only bounded PNG and JPEG raster previews are supported", "Not shown here"],
  ["only regular project files can be read", "Not a regular file"],
  ["project not found", null],
  ["The request failed.", null],
];

for (const [message, words] of REFUSAL_CASES) {
  test(`the engine's ${JSON.stringify(message)} reads ${JSON.stringify(words)}`, () => {
    assert.equal(fileRefusal(message), words);
  });
}

const PROJECT_FILES: readonly (readonly [string, string, string | null])[] = [
  ["/projects/atlas", "/projects/atlas/docs/report.md", "docs/report.md"],
  ["/projects/atlas/", "/projects/atlas/report.md", "report.md"],
  ["/projects/atlas", "/projects/atlas-old/report.md", null],
  ["/projects/atlas", "/projects/atlas/../secrets/key", null],
  ["/projects/atlas", "/projects/atlas/docs/./report.md", null],
  ["/projects/atlas", "/projects/atlas//report.md", null],
  ["/projects/atlas", "/projects/atlas/", null],
  ["/projects/atlas", "/projects/atlas", null],
  ["/projects/atlas", "/etc/passwd", null],
  ["/projects/atlas", "/projects/atlas/docs\\report.md", null],
];

for (const [cwd, path, inside] of PROJECT_FILES) {
  test(`${path} in a project at ${cwd} is ${inside === null ? "not one of its files" : inside}`, () => {
    assert.equal(projectFile(cwd, path), inside);
  });
}
