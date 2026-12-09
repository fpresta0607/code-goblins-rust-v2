import type { IconName } from "../Icon";
import type { FileListView, FileShown } from "../ui/files/file-types";

export type FolderEntry ={ kind: "folder"; name: string; path: string; fileCount: number } | { kind: "file"; name: string; path: string };
export type FileKind = { kind: "text" } | { kind: "picture" } | { kind: "other"; name: string };

export const SEARCH_LIMIT = 50;
export const ROOT_LABEL = "All files";

const PICTURE_EXTENSIONS: readonly string[] = ["png", "jpg", "jpeg"];
const NAMED_KINDS: Readonly<Record<string, string>> = {
  pdf: "PDF document",
  zip: "ZIP archive",
  gz: "Compressed file",
  tgz: "Compressed file",
  xz: "Compressed file",
  tar: "Archive",
  "7z": "Archive",
  gif: "GIF picture",
  webp: "WebP picture",
  avif: "AVIF picture",
  bmp: "Bitmap picture",
  tif: "TIFF picture",
  tiff: "TIFF picture",
  ico: "Icon",
  psd: "Photoshop file",
  woff: "Font",
  woff2: "Font",
  ttf: "Font",
  otf: "Font",
  mp3: "Audio",
  wav: "Audio",
  ogg: "Audio",
  flac: "Audio",
  mp4: "Video",
  mov: "Video",
  webm: "Video",
  exe: "Program",
  dll: "Library",
  so: "Library",
  dylib: "Library",
  wasm: "WebAssembly module",
  jar: "Java archive",
  sqlite: "Database",
  sqlite3: "Database",
  docx: "Word document",
  xlsx: "Spreadsheet",
  pptx: "Presentation",
};
const REFUSALS: readonly (readonly [string, string])[] = [
  ["exceeds the preview size limit", "Too large to show"],
  ["exceed the preview limit", "Too large to show"],
  ["file is binary", "Not text"],
  ["not UTF-8 text", "Not UTF-8 text"],
  ["PNG and JPEG raster previews", "Not shown here"],
  ["only regular project files", "Not a regular file"],
];

export function baseName(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

export function projectFile(cwd: string, path: string): string | null {
  const root = cwd.endsWith("/") ? cwd : `${cwd}/`;
  if (!path.startsWith(root)) return null;
  const inside = path.slice(root.length);
  return inside.includes("\\") || inside.split("/").some((segment) => segment === "" || segment === "." || segment === "..") ? null : inside;
}

export function folderOf(path: string): string {
  const slash = path.lastIndexOf("/");
  return slash < 0 ? "" : path.slice(0, slash);
}

const byName = (a: { name: string }, b: { name: string }) => a.name.localeCompare(b.name);

export function folderEntries(paths: readonly string[], folder: string): FolderEntry[] {
  const prefix = folder ? `${folder}/` : "";
  const folders = new Map<string, number>();
  const files: FolderEntry[] = [];
  for (const path of paths) {
    if (!path.startsWith(prefix)) continue;
    const rest = path.slice(prefix.length);
    const slash = rest.indexOf("/");
    if (slash < 0) files.push({ kind: "file", name: rest, path });
    else folders.set(rest.slice(0, slash), (folders.get(rest.slice(0, slash)) ?? 0) + 1);
  }
  const folderRows = [...folders].map(([name, fileCount]): FolderEntry => ({ kind: "folder", name, path: `${prefix}${name}`, fileCount }));
  return [...folderRows.sort(byName), ...files.sort(byName)];
}

export function byRelevance(search: string): (a: string, b: string) => number {
  const rank = (path: string) => {
    const name = baseName(path).toLowerCase();
    return name.startsWith(search) ? 0 : name.includes(search) ? 1 : 2;
  };
  return (a, b) => rank(a) - rank(b) || a.length - b.length || a.localeCompare(b);
}

export function searchPaths(paths: readonly string[], query: string, limit: number): { matches: string[]; total: number } {
  const search = query.trim().toLowerCase();
  if (!search) return { matches: [], total: 0 };
  const found = paths.filter((path) => path.toLowerCase().includes(search)).sort(byRelevance(search));
  return { matches: found.slice(0, limit), total: found.length };
}

export function fileKind(path: string): FileKind {
  const name = baseName(path);
  const dot = name.lastIndexOf(".");
  const extension = dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
  if (PICTURE_EXTENSIONS.includes(extension)) return { kind: "picture" };
  const named = Object.hasOwn(NAMED_KINDS, extension) ? NAMED_KINDS[extension] : undefined;
  return named ? { kind: "other", name: named } : { kind: "text" };
}

export function lineCount(content: string): number {
  if (content === "") return 0;
  const lines = content.split("\n").length;
  return content.endsWith("\n") ? lines - 1 : lines;
}

export function countOf(count: number, noun: string): string {
  return `${count.toLocaleString("en-US")} ${count === 1 ? noun : `${noun}s`}`;
}

export function fileRefusal(message: string): string | null {
  return REFUSALS.find(([phrase]) => message.includes(phrase))?.[1] ?? null;
}

export function fileIcon(path: string): IconName {
  return fileKind(path).kind === "picture" ? "image" : "file";
}

export function fileListView(list: { paths: readonly string[]; isTruncated: boolean }, folder: string, query: string): FileListView {
  if (query.trim()) {
    const { matches, total } = searchPaths(list.paths, query, SEARCH_LIMIT);
    return {
      kind: "search",
      rows: matches.map((path) => ({ path, name: baseName(path), icon: fileIcon(path), folder: folderOf(path) || undefined, isFolder: false })),
      moreCount: total - matches.length,
    };
  }
  const parent = folderOf(folder);
  return {
    kind: "folder",
    label: folder || ROOT_LABEL,
    up: folder ? { title: parent ? baseName(parent) : ROOT_LABEL, path: parent } : null,
    rows: folderEntries(list.paths, folder).map((entry) =>
      entry.kind === "folder"
        ? { path: entry.path, name: entry.name, icon: "folder", hint: countOf(entry.fileCount, "file"), isFolder: true }
        : { path: entry.path, name: entry.name, icon: fileIcon(entry.path), isFolder: false },
    ),
    isTruncated: list.isTruncated,
  };
}

export function shownDetail(path: string, shown: FileShown | null): string | null {
  const kind = fileKind(path);
  if (kind.kind === "other") return kind.name;
  if (shown?.kind === "text") return countOf(lineCount(shown.content), "line");
  if (shown?.kind === "picture") return `${shown.width} by ${shown.height}`;
  return null;
}
