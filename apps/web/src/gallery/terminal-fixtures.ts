import type { TerminalRowView } from "../ui/terminal/terminal-types";

export const TERMINALS: readonly TerminalRowView[] = [
  { id: "terminal-1", title: "atlas", detail: "running" },
  { id: "terminal-2", title: "atlas 2", detail: "starting" },
  { id: "terminal-3", title: "shop-api", detail: "uncertain" },
];

export const FOLDERS: readonly TerminalRowView[] = [
  { id: "atlas", title: "atlas", detail: "/home/owner/code/atlas" },
  { id: "shop-api", title: "shop-api", detail: "/home/owner/code/clients/northwind/services/shop-api-with-a-long-folder-name" },
];
