import type { ConnectorView } from "../ui/connections/connection-types";

export const GITHUB_CONNECTOR: ConnectorView = {
  id: "github",
  name: "GitHub",
  toolCount: 3,
  waitingCount: 1,
  state: "waiting",
  facts: [
    { icon: "key", text: "Needs you to sign in", tone: "waiting" },
    { icon: "globe", text: "Runs on a remote server" },
    { icon: "shield", text: "Asks you before each call" },
  ],
  tools: ["Search issues", "Create issue", "List pull requests"],
  calls: [
    { id: "atlas:search", tool: "Search issues", detail: "Atlas, just now", state: "waiting" },
    { id: "atlas:pulls", tool: "List pull requests", detail: "Atlas, 2m ago", state: "working" },
    { id: "shop:create", tool: "Create issue", detail: "shop-api, 30m ago", state: "done" },
    { id: "shop:lost", tool: "Create issue", detail: "shop-api, 2h ago", state: "unknown" },
    { id: "atlas:refused", tool: "Create issue", detail: "Atlas, 3d ago", state: "denied" },
  ],
};

export const SENTRY_CONNECTOR: ConnectorView = {
  id: "sentry",
  name: "Sentry",
  toolCount: 1,
  waitingCount: 0,
  state: "off",
  facts: [
    { icon: "globe", text: "Runs on a remote server" },
    { icon: "shield", text: "Runs its tools without asking" },
  ],
  tools: ["List issues"],
  calls: [],
};

export const BROWSER_CONNECTOR: ConnectorView = {
  id: "browser-tools",
  name: "Browser tools",
  toolCount: 0,
  waitingCount: 0,
  state: "on",
  facts: [
    { icon: "screen", text: "Runs on your computer" },
    { icon: "shield", text: "Asks you before each call" },
  ],
  tools: [],
  calls: [],
};

export const CONNECTORS: readonly ConnectorView[] = [BROWSER_CONNECTOR, GITHUB_CONNECTOR, SENTRY_CONNECTOR];
