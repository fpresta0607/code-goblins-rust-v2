export type AgentStatus = "signed-in" | "found" | "signing-in" | "missing" | "installing" | "installed" | "failed" | "install-failed" | "unavailable";

const STATUS_TEXT: Readonly<Record<AgentStatus, string>> = {
  "signed-in": "Signed in",
  found: "Found",
  "signing-in": "Signing in",
  missing: "Setup needed",
  installing: "Installing",
  installed: "Unchecked",
  failed: "Check failed",
  "install-failed": "Install failed",
  unavailable: "Unavailable",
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
