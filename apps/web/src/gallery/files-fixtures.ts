import { fileListView } from "../shell/files-model";
import type { FileListView } from "../ui/files/file-types";
import type { PickerRow } from "../ui/project-picker";

export const PROJECT_ROWS: readonly PickerRow[] = [
  { id: "atlas", title: "Atlas", detail: "/code/atlas" },
  { id: "shop-api", title: "shop-api", detail: "/code/shop-api" },
];

export const QUEST_ROWS: readonly PickerRow[] = [{ id: "task-login", title: "Login timeout fix", detail: "Atlas" }];

const PATHS = ["README.md", "Cargo.toml", "src/main.rs", "src/auth/session.rs", "src/auth/token.rs", "docs/diagram.png", "docs/manual.pdf"];

export const ROOT_LIST: FileListView = fileListView({ paths: PATHS, isTruncated: false }, "", "");
export const FOLDER_LIST: FileListView = fileListView({ paths: PATHS, isTruncated: true }, "src/auth", "");
export const SEARCH_LIST: FileListView = fileListView({ paths: [...PATHS, ...Array.from({ length: 60 }, (_, index) => `notes/login-session-${index}.md`)], isTruncated: false }, "", "session");
export const NO_MATCH_LIST: FileListView = fileListView({ paths: PATHS, isTruncated: false }, "", "zebra");

export const SESSION_SOURCE = ["pub struct Session {", "    token: Token,", "    refresh_at: u64,", "}", ""].join("\n");
