import type { IconName } from "../../Icon";

export type FileRowView = { path: string; name: string; icon: IconName; hint?: string; folder?: string; isFolder: boolean };

export type FileListView =
  | { kind: "folder"; label: string; up: { title: string; path: string } | null; rows: readonly FileRowView[]; isTruncated: boolean }
  | { kind: "search"; rows: readonly FileRowView[]; moreCount: number };

export type FileShown = { kind: "text"; content: string } | { kind: "picture"; url: string; width: number; height: number } | { kind: "note"; text: string };
