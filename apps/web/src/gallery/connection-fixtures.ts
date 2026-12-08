import type { ConnectorView } from "../ui/connections/connection-types";

export const GITHUB_CONNECTOR: ConnectorView = {
  id: "github",
  name: "GitHub",
  toolCount: 3,
  state: "waiting",
  facts: [
    { icon: "globe", text: "Remote server" },
    { icon: "shield", text: "Asks first" },
    { icon: "key", text: "Needs sign-in" },
  ],
  tools: ["search_issues", "create_issue", "list_pull_requests"],
  calls: [
    { id: "atlas:search", tool: "search_issues", detail: "Atlas, just now", state: "waiting" },
    { id: "atlas:pulls", tool: "list_pull_requests", detail: "Atlas, 2m ago", state: "running" },
    { id: "shop:create", tool: "create_issue", detail: "shop-api, 30m ago", state: "ran" },
    { id: "shop:lost", tool: "create_issue", detail: "shop-api, 2h ago", state: "unknown" },
    { id: "atlas:refused", tool: "create_issue", detail: "Atlas, 3d ago", state: "denied" },
  ],
};

export const SENTRY_CONNECTOR: ConnectorView = {
  id: "sentry",
  name: "Sentry",
  toolCount: 1,
  state: "off",
  facts: [
    { icon: "globe", text: "Remote server" },
    { icon: "shield", text: "No approval" },
  ],
  tools: ["list_issues"],
  calls: [],
};

export const BROWSER_CONNECTOR: ConnectorView = {
  id: "browser-tools",
  name: "Browser tools",
  toolCount: 0,
  state: "on",
  facts: [
    { icon: "terminal", text: "Local process" },
    { icon: "shield", text: "Asks first" },
  ],
  tools: [],
  calls: [],
};

export const CONNECTORS: readonly ConnectorView[] = [BROWSER_CONNECTOR, GITHUB_CONNECTOR, SENTRY_CONNECTOR];
