import type { ConnectorCall, ConnectorDetail, ConnectorSignIn } from "../connections-api";
import { formatAge } from "../decision-queue.ts";
import type { CardFact } from "../ui/cards/fact-list";
import type { CallState, CallView, ConnectorView } from "../ui/connections/connection-types";

type ProjectName = { id: string; name: string };

const CALL_STATES: Readonly<Record<ConnectorCall["state"], CallState>> = {
  awaiting_approval: "waiting",
  pending: "running",
  complete: "ran",
  uncertain: "unknown",
  denied: "denied",
};

const SIGN_IN_WORDS: Readonly<Record<ConnectorSignIn["readiness"], string>> = {
  declared_ready: "Marked ready",
  needs_login: "Needs sign-in",
  unchecked: "Not checked",
};

function facts(connector: ConnectorDetail, signIns: readonly ConnectorSignIn[]): CardFact[] {
  const where: CardFact = connector.transport.kind === "http" ? { icon: "globe", text: "Remote server" } : { icon: "terminal", text: "Local process" };
  const approval: CardFact = { icon: "shield", text: connector.approval_required ? "Asks first" : "No approval" };
  if (!connector.auth_profile_id) return [where, approval];
  const signIn = signIns.find((candidate) => candidate.id === connector.auth_profile_id);
  return [where, approval, { icon: "key", text: signIn ? SIGN_IN_WORDS[signIn.readiness] : "Sign-in missing" }];
}

function callDetail(call: ConnectorCall, projects: readonly ProjectName[], nowMs: number): string {
  const project = projects.find((candidate) => candidate.id === call.project_id)?.name ?? call.project_id;
  const age = formatAge(call.created_at_ms, nowMs);
  return `${project}, ${age === "now" ? "just now" : `${age} ago`}`;
}

export function connectorViews(
  connectors: readonly ConnectorDetail[],
  signIns: readonly ConnectorSignIn[],
  calls: readonly ConnectorCall[],
  projects: readonly ProjectName[],
  nowMs: number,
): ConnectorView[] {
  return connectors.map((connector) => {
    const own = calls
      .filter((call) => call.server_id === connector.id)
      .sort((a, b) => b.created_at_ms - a.created_at_ms || a.operation_id.localeCompare(b.operation_id));
    const isWaiting = own.some((call) => call.state === "awaiting_approval");
    return {
      id: connector.id,
      name: connector.label,
      toolCount: connector.allowed_tools.length,
      state: !connector.enabled ? "off" : isWaiting ? "waiting" : "on",
      facts: facts(connector, signIns),
      tools: connector.allowed_tools,
      calls: own.map(
        (call): CallView => ({ id: `${call.project_id}:${call.operation_id}`, tool: call.tool, detail: callDetail(call, projects, nowMs), state: CALL_STATES[call.state] }),
      ),
    };
  });
}
