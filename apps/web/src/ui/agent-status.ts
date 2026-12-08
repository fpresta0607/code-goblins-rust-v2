/** An agent as the first run shows it. Installed and failed name a probe that has not passed;
    install-failed and unavailable name a registry agent that is not installed. */
export type AgentStatus = "signed-in" | "found" | "missing" | "installed" | "failed" | "install-failed" | "unavailable";

const STATUS_TEXT: Readonly<Record<AgentStatus, string>> = {
  "signed-in": "found on this computer",
  found: "found, not signed in",
  missing: "not installed",
  installed: "installed, not checked yet",
  failed: "failed its check",
  "install-failed": "install failed",
  unavailable: "not available here",
};

const ACTION_LABEL: Readonly<Record<AgentStatus, string | null>> = {
  "signed-in": null,
  found: "Sign in",
  missing: "Install",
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
