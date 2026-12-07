import type { IJsonModel, IJsonTabNode } from "flexlayout-react";
import type { IconName } from "./Icon";

export const PANE_KINDS = [
  "chat",
  "crew",
  "terminal",
  "browser",
  "board",
  "tasks",
  "ceo",
  "command-center",
  "resources",
  "connections",
  "quick-connect",
  "context",
  "files",
  "review",
  "changes",
  "verification",
] as const;
export type ToolKind = (typeof PANE_KINDS)[number];
export type PaneKind = ToolKind | "picker";
export interface ViewConfig {
  view_id: string;
  kind: PaneKind;
  project_id: string;
  reference_id?: string;
}
export const PANE_META: Record<PaneKind, { title: string; icon: IconName }> = {
  picker: { title: "New tile", icon: "plus" },
  chat: { title: "Chat", icon: "comment" },
  crew: { title: "Crew", icon: "stacked" },
  terminal: { title: "Terminal", icon: "terminal" },
  browser: { title: "Browser", icon: "screen" },
  board: { title: "Board", icon: "kanban" },
  tasks: { title: "Tasks", icon: "task" },
  ceo: { title: "CEO", icon: "comment" },
  "command-center": { title: "Command Center", icon: "command-center" },
  resources: { title: "Resources", icon: "drive" },
  connections: { title: "Connections", icon: "plug" },
  "quick-connect": { title: "Quick Connect", icon: "plug" },
  context: { title: "Context", icon: "database" },
  files: { title: "Files", icon: "folder" },
  review: { title: "Review", icon: "images" },
  changes: { title: "Changes", icon: "pull-request" },
  verification: { title: "Verification", icon: "shield" },
};
export const LAYOUT_VERSION = 2;
export const MAX_VIEWS = 32;
export const layoutKey = (project: string) =>
  `goblins.workspace.layout.v${LAYOUT_VERSION}.${project}`;
export const PROJECT_SELECTION_KEY = "goblins.workspace.project.v2";

export function newView(
  kind: PaneKind,
  project: string,
  reference?: string,
): IJsonTabNode {
  const id = `view-${crypto.randomUUID()}`;
  return {
    type: "tab",
    id,
    name: PANE_META[kind].title,
    component: kind,
    config: {
      view_id: id,
      kind,
      project_id: project,
      ...(reference ? { reference_id: reference } : {}),
    } satisfies ViewConfig,
  };
}

/** Keep the pane identity and dock placement; selecting a tool is not a launch. */
export function selectTool(view: ViewConfig, kind: ToolKind, reference?: string, title?: string) {
  if (view.kind !== "picker" || !PANE_KINDS.includes(kind))
    throw new Error("Only an empty tile can select a tool.");
  return {
    name: kind === "chat" && reference ? (title || "Chat").slice(0, 36) : PANE_META[kind].title,
    component: kind,
    config: { view_id: view.view_id, project_id: view.project_id, kind, ...(kind === "chat" && reference ? { reference_id: reference } : {}) } satisfies ViewConfig,
  };
}

export function defaultLayout(project: string, ceoChatId?: string): IJsonModel {
  const first = newView("chat", project, ceoChatId);
  if (ceoChatId) first.name = "CEO";
  return {
    global: {
      tabEnablePopout: false,
      tabEnableFloat: false,
      tabEnableRename: true,
      tabEnableClose: true,
      tabSetEnableMaximize: true,
      tabSetMinWidth: 230,
      tabSetMinHeight: 180,
      tabSetEnableDeleteWhenEmpty: true,
    },
    borders: [],
    layout: {
      type: "row",
      id: "workspace",
      children: [
        {
          type: "tabset",
          id: "conversations",
          weight: ceoChatId ? 100 : 44,
          active: true,
          children: [first],
        },
        ...(ceoChatId ? [] : [{
          type: "row" as const,
          id: "tools",
          weight: 56,
          children: [
            {
              type: "tabset" as const,
              id: "workbench",
              weight: 68,
              children: [
                newView("board", project),
                newView("files", project),
                newView("browser", project),
              ],
            },
            {
              type: "tabset" as const,
              id: "console",
              weight: 32,
              children: [newView("terminal", project)],
            },
          ],
        }]),
      ],
    },
  };
}

export function readLayout(
  serialized: string | null,
  project: string,
): IJsonModel | null {
  if (!serialized || serialized.length > 256 * 1024) return null;
  try {
    const value: unknown = JSON.parse(serialized);
    if (
      !value ||
      typeof value !== "object" ||
      !("version" in value) ||
      value.version !== LAYOUT_VERSION ||
      !("layout" in value)
    )
      return null;
    const layout = value.layout as IJsonModel;
    if (
      !layout?.layout ||
      layout.layout.type !== "row" ||
      Object.keys(layout.subLayouts || {}).length ||
      Object.keys(layout.popouts || {}).length
    )
      return null;
    const ids = new Set<string>();
    let invalid = false;
    const visit = (node: unknown, depth: number) => {
      if (depth > 20 || !node || typeof node !== "object") {
        invalid = true;
        return;
      }
      const item = node as Record<string, unknown>;
      if (item.type === "tab") {
        const config = item.config as ViewConfig | undefined;
        if (
          typeof item.id !== "string" ||
          ids.has(item.id) ||
          !config ||
          config.view_id !== item.id ||
          config.project_id !== project ||
          config.kind !== item.component ||
          (config.kind !== "picker" && !PANE_KINDS.includes(config.kind))
        )
          invalid = true;
        if (typeof item.id === "string") ids.add(item.id);
      } else if (Array.isArray(item.children))
        item.children.forEach((child) => visit(child, depth + 1));
      else invalid = true;
    };
    visit(layout.layout, 0);
    if (invalid || ids.size > MAX_VIEWS) return null;
    return {
      ...layout,
      global: {
        ...layout.global,
        tabEnablePopout: false,
        tabEnableFloat: false,
      },
    };
  } catch {
    return null;
  }
}

export const serializeLayout = (layout: IJsonModel) =>
  JSON.stringify({ version: LAYOUT_VERSION, layout });
