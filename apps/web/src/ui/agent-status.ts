export type AgentStatus = "signed-in" | "found" | "signing-in" | "missing" | "installing" | "installed" | "failed" | "install-failed" | "unavailable";

const STATUS_TEXT: Readonly<Record<AgentStatus, string>> = {
  "signed-in": "found on this computer",
  found: "found, not signed in",
  "signing-in": "found, signing in",
  missing: "not installed",
  installing: "installing",
  installed: "installed, not checked yet",
  failed: "failed its check",
  "install-failed": "install failed",
  unavailable: "not available here",
};

const ACTION_LABEL: Readonly<Record<AgentStatus, string | null>> = {
  "signed-in": null,
  found: "Sign in",
  "signing-in": null,
  missing: "Install",
  installing: null,
  installed: null,
  failed: null,
  "install-failed": "Install",
  unavailable: null,
};

export function agentStatusText(status: AgentStatus): string {
  return STATUS_TEXT[status];
}

export function agentActionLabel(status: AgentStatus): string | null {
  return ACTION_LABEL[status];
}
