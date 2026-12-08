export type AgentStatus = "signed-in" | "found" | "missing";

const STATUS_TEXT: Readonly<Record<AgentStatus, string>> = {
  "signed-in": "found on this computer",
  found: "found, not signed in",
  missing: "not installed",
};

const ACTION_LABEL: Readonly<Record<AgentStatus, string | null>> = {
  "signed-in": null,
  found: "Sign in",
  missing: "Install",
};

export function agentStatusText(status: AgentStatus): string {
  return STATUS_TEXT[status];
}

export function agentActionLabel(status: AgentStatus): string | null {
  return ACTION_LABEL[status];
}
