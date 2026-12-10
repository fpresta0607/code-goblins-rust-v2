import test from "node:test";
import assert from "node:assert/strict";
import { ATTACHMENT_STORAGE_KEY, LONG_PASTE_BYTES, MAX_ATTACHMENTS, MAX_FILE_BYTES, attachmentNotice, createAttachmentStore, fileNameHeader, isLongPaste, isUnserved, pasteAction, readyIds, roomFor, folderFiles, takable, takenFiles, type FolderEntry, type PasteAction, type StoredAttachment } from "./chat-attachments.ts";
import { ApiError } from "./client.ts";
import type { PreferenceStorage } from "./shell/preferences.ts";

function memoryStorage(initial: Record<string, string> = {}): PreferenceStorage & { stored: Map<string, string> } {
  const stored = new Map(Object.entries(initial));
  return { stored, getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => void stored.set(key, value) };
}

const kept = (storage: { stored: Map<string, string> }): unknown => JSON.parse(storage.stored.get(ATTACHMENT_STORAGE_KEY) ?? "null");
const NOTES: StoredAttachment = { id: "a".repeat(64), name: "notes.md", kind: "text", bytes: 8 };
const DIAGRAM: StoredAttachment = { id: "b".repeat(64), name: "diagram.png", kind: "image", bytes: 2048 };

test("a file is a row from the moment it is added, and is ready once the engine has it", () => {
  const store = createAttachmentStore(memoryStorage());
  store.begin("pip", { key: "one", name: "notes.md", bytes: 8 });
  assert.deepEqual(store.read("pip"), [{ key: "one", id: null, name: "notes.md", kind: null, bytes: 8 }]);
  assert.deepEqual(readyIds(store.read("pip")), null);
  store.settle("pip", "one", NOTES);
  assert.deepEqual(store.read("pip"), [{ key: "one", ...NOTES }]);
  assert.deepEqual(readyIds(store.read("pip")), [NOTES.id]);
  assert.deepEqual(store.read("ceo"), []);
});

test("ready attachments survive a reload, and one still being added does not", () => {
  const storage = memoryStorage();
  const store = createAttachmentStore(storage);
  store.begin("pip", { key: "one", name: "notes.md", bytes: 8 });
  store.settle("pip", "one", NOTES);
  store.begin("pip", { key: "two", name: "diagram.png", bytes: 2048 });
  assert.deepEqual(kept(storage), [["pip", [NOTES]]]);
  assert.deepEqual(createAttachmentStore(storage).read("pip"), [{ key: NOTES.id, ...NOTES }]);
});

test("a removed attachment leaves the device", () => {
  const storage = memoryStorage();
  const store = createAttachmentStore(storage);
  store.begin("pip", { key: "one", name: "notes.md", bytes: 8 });
  store.settle("pip", "one", NOTES);
  store.drop("pip", "one");
  assert.deepEqual(store.read("pip"), []);
  assert.deepEqual(kept(storage), []);
});

test("sending clears what was sent and keeps what was added since", () => {
  const storage = memoryStorage();
  const store = createAttachmentStore(storage);
  store.begin("pip", { key: "one", name: "notes.md", bytes: 8 });
  store.settle("pip", "one", NOTES);
  store.begin("pip", { key: "two", name: "diagram.png", bytes: 2048 });
  store.settle("pip", "two", DIAGRAM);
  store.clear("pip", [NOTES.id]);
  assert.deepEqual(store.read("pip"), [{ key: "two", ...DIAGRAM }]);
  assert.deepEqual(kept(storage), [["pip", [DIAGRAM]]]);
});

test("the same bytes added twice are one row", () => {
  const store = createAttachmentStore(memoryStorage());
  store.begin("pip", { key: "one", name: "notes.md", bytes: 8 });
  store.settle("pip", "one", NOTES);
  store.begin("pip", { key: "two", name: "copy of notes.md", bytes: 8 });
  store.settle("pip", "two", NOTES);
  assert.deepEqual(store.read("pip"), [{ key: "one", ...NOTES }]);
});

test("a row removed while it was being added stays removed when the engine answers", () => {
  const store = createAttachmentStore(memoryStorage());
  store.begin("pip", { key: "one", name: "notes.md", bytes: 8 });
  store.drop("pip", "one");
  store.settle("pip", "one", NOTES);
  assert.deepEqual(store.read("pip"), []);
});

test("the rows read the same until one changes, and every change is announced", () => {
  const store = createAttachmentStore(memoryStorage());
  let changes = 0;
  const unsubscribe = store.subscribe(() => changes++);
  assert.equal(store.read("pip"), store.read("pip"));
  store.begin("pip", { key: "one", name: "notes.md", bytes: 8 });
  const added = store.read("pip");
  assert.equal(store.read("pip"), added);
  store.settle("pip", "one", NOTES);
  assert.notEqual(store.read("pip"), added);
  assert.equal(changes, 2);
  unsubscribe();
  store.drop("pip", "one");
  assert.equal(changes, 2);
});

test("an engine found to have no upload route is remembered until the next load", () => {
  const storage = memoryStorage();
  const store = createAttachmentStore(storage);
  let changes = 0;
  store.subscribe(() => changes++);
  assert.equal(store.isServed(), true);
  store.markUnserved();
  assert.equal(store.isServed(), false);
  assert.equal(changes, 1);
  assert.equal(createAttachmentStore(storage).isServed(), true);
});

test("only a missing route means the engine does not take attachments", () => {
  assert.equal(isUnserved(new ApiError("not found", 404)), true);
  assert.equal(isUnserved(new ApiError("", 405)), true);
  assert.equal(isUnserved(new ApiError("the project's attachments are full", 409)), false);
  assert.equal(isUnserved(new TypeError("Failed to fetch")), false);
});

test("stored attachments this build cannot read are ignored", () => {
  for (const stored of ["not json", JSON.stringify({ pip: [] }), JSON.stringify([["pip", [{ id: 4 }]]]), JSON.stringify([["pip", [{ ...NOTES, kind: "folder" }]]])]) {
    assert.deepEqual(createAttachmentStore(memoryStorage({ [ATTACHMENT_STORAGE_KEY]: stored })).read("pip"), []);
  }
});

test("a paste is long when it is over the size the engine keeps as a file, counted in bytes", () => {
  assert.equal(isLongPaste("a".repeat(LONG_PASTE_BYTES)), false);
  assert.equal(isLongPaste("a".repeat(LONG_PASTE_BYTES + 1)), true);
  assert.equal(isLongPaste("é".repeat(LONG_PASTE_BYTES / 2)), false);
  assert.equal(isLongPaste("é".repeat(LONG_PASTE_BYTES / 2 + 1)), true);
  assert.equal(isLongPaste(""), false);
});

test("a message carries at most eight attachments", () => {
  const store = createAttachmentStore(memoryStorage());
  assert.equal(roomFor(store.read("pip"), 3), 3);
  for (let index = 0; index < MAX_ATTACHMENTS - 1; index++) store.begin("pip", { key: `row-${index}`, name: "notes.md", bytes: 8 });
  assert.equal(roomFor(store.read("pip"), 3), 1);
  store.begin("pip", { key: "last", name: "notes.md", bytes: 8 });
  assert.equal(roomFor(store.read("pip"), 3), 0);
});

const NOTICES: readonly (readonly [string, unknown, { text: string; tone: "muted" | "danger" }])[] = [
  ["an engine with no upload route", new ApiError("not found", 404), { text: "Attachments are not reported yet", tone: "muted" }],
  ["an engine that refuses the method", new ApiError("", 405), { text: "Attachments are not reported yet", tone: "muted" }],
  ["a file over the size limit", new ApiError("the file is larger than 20 MiB", 413), { text: "Not added: the file is larger than 20 MiB", tone: "danger" }],
  ["a full project", new ApiError("the project's attachments are full", 409), { text: "Not added: the project's attachments are full", tone: "danger" }],
  ["a request that never arrived", new TypeError("Failed to fetch"), { text: "Not added: Failed to fetch", tone: "danger" }],
];

for (const [name, error, expected] of NOTICES) {
  test(`${name} is said in one line`, () => {
    assert.deepEqual(attachmentNotice(error), expected);
  });
}

const LONG = "a".repeat(LONG_PASTE_BYTES + 1);

const PASTES: readonly (readonly [string, { fileCount: number; text: string; hasMarkup: boolean }, PasteAction])[] = [
  ["a copied picture is attached", { fileCount: 1, text: "", hasMarkup: true }, "attach"],
  ["a file copied in the file manager is attached, not typed as its name", { fileCount: 1, text: "notes.md", hasMarkup: false }, "attach"],
  ["formatted text that also carries a picture of itself is text", { fileCount: 1, text: "Total 42", hasMarkup: true }, "leave"],
  ["long formatted text is kept as a file of its words", { fileCount: 1, text: LONG, hasMarkup: true }, "keep-as-file"],
  ["a long paste is kept as a file", { fileCount: 0, text: LONG, hasMarkup: false }, "keep-as-file"],
  ["a short paste is left to the field", { fileCount: 0, text: "a short line", hasMarkup: false }, "leave"],
  ["an empty clipboard is left to the field", { fileCount: 0, text: "", hasMarkup: false }, "leave"],
];

for (const [name, clip, expected] of PASTES) {
  test(name, () => {
    assert.equal(pasteAction(clip), expected);
  });
}

test("a file name travels in a header as its UTF-8 bytes", () => {
  assert.equal(fileNameHeader("notes.md"), "notes.md");
  assert.equal(fileNameHeader("caf\u00e9 one.md"), "caf\u00c3\u00a9 one.md");
  assert.equal(fileNameHeader("\u65e5.md"), "\u00e6\u0097\u00a5.md");
});

test("a file name with a control character has no header form", () => {
  assert.equal(fileNameHeader("line\nbreak.md"), null);
  assert.equal(fileNameHeader("nul\u0000.md"), null);
  assert.equal(fileNameHeader("tab\there.md"), null);
  assert.equal(fileNameHeader("delete\u007f.md"), null);
});

type FakeTree = { [name: string]: string | FakeTree | null };

/** A folder entry as a browser gives it for a drop, read in batches of two. */
function folder(fullPath: string, tree: FakeTree, renamed: Record<string, string> = {}): FolderEntry {
  const name = fullPath.split("/").at(-1) ?? "";
  const entries = Object.entries(tree).map(([child, content]): FolderEntry => {
    const path = renamed[child] ?? `${fullPath}/${child}`;
    if (content === null) return { isFile: false, isDirectory: false, name: child, fullPath: path };
    if (typeof content === "string") return { isFile: true, isDirectory: false, name: child, fullPath: path, file: (found) => found(new File([content], child)) };
    return folder(path, content);
  });
  return {
    isFile: false,
    isDirectory: true,
    name,
    fullPath,
    createReader: () => {
      let next = 0;
      return {
        readEntries: (found) => {
          found(entries.slice(next, next + 2));
          next += 2;
        },
      };
    },
  };
}

const item = (file: File, entry: FolderEntry | null) => ({ kind: "file", getAsFile: () => file, webkitGetAsEntry: () => entry });

test("a drop gives its files and its folders apart", () => {
  const notes = new File(["# Notes\n"], "notes.md");
  const src = folder("/src", {});
  const words = { kind: "string", getAsFile: () => null, webkitGetAsEntry: () => null };
  assert.deepEqual(takenFiles([words, item(notes, null)]), { files: [notes], folders: [] });
  assert.deepEqual(takenFiles([item(new File([], "src"), src), item(notes, null)]), { files: [notes], folders: [src] });
});

test("a folder gives each of its files named by its path from the folder", async () => {
  const read = await folderFiles(folder("/src", { "main.rs": "fn main() {}", lib: { "one.rs": "1", deeper: { "two.rs": "2" } }, "notes.md": "# Notes" }), MAX_ATTACHMENTS);
  assert.equal(read.refusal, null);
  assert.deepEqual(read.files.map(({ name }) => name).sort(), ["src/lib/deeper/two.rs", "src/lib/one.rs", "src/main.rs", "src/notes.md"]);
  assert.equal(await read.files.find(({ name }) => name === "src/lib/deeper/two.rs")?.file.text(), "2");
});

const FOLDER_REFUSALS: readonly (readonly [string, FolderEntry, number, string])[] = [
  ["more files than fit", folder("/src", { "a.rs": "a", "b.rs": "b", "c.rs": "c" }), 2, "only 2 more files fit, and the folder holds more"],
  ["a name that climbs out of it", folder("/src", { "a.rs": "a" }, { "a.rs": "/src/../secrets.txt" }), MAX_ATTACHMENTS, "a folder's files must stay inside it"],
  ["a path outside it", folder("/src", { "a.rs": "a" }, { "a.rs": "/elsewhere/a.rs" }), MAX_ATTACHMENTS, "a folder's files must stay inside it"],
  ["a link", folder("/src", { "a.rs": "a", current: null }), MAX_ATTACHMENTS, "the folder holds a link or something else that is not a file"],
  ["nothing at all", folder("/src", { empty: {} }), MAX_ATTACHMENTS, "the folder holds no files"],
];

for (const [name, subject, room, refusal] of FOLDER_REFUSALS) {
  test(`a folder holding ${name} is refused whole in plain words`, async () => {
    assert.deepEqual(await folderFiles(subject, room), { files: [], refusal });
  });
}

test("a file at the size limit is taken and one byte more is refused in plain words", () => {
  const largest = { size: MAX_FILE_BYTES };
  const larger = { size: MAX_FILE_BYTES + 1 };
  assert.deepEqual(takable([largest]), { files: [largest], notice: null });
  assert.deepEqual(takable([larger, largest]), { files: [largest], notice: { text: "Not added: a file is at most 20 MiB", tone: "danger" } });
});
