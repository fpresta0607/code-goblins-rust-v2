import type { ConnectorCall, ConnectorDetail, ConnectorSignIn } from "../connections-api";
import { formatAge } from "../decision-queue.ts";
import { toWords } from "../stream-items.ts";
import type { CardFact } from "../ui/cards/fact-list";
import type { CallState, CallView, ConnectorView } from "../ui/connections/connection-types";

type ProjectName = { id: string; name: string };

const CALL_STATES: Readonly<Record<ConnectorCall["state"], CallState>> = {
  awaiting_approval: "waiting",
  pending: "working",
  complete: "done",
  uncertain: "unknown",
  denied: "denied",
};

const SIGN_IN_FACTS: Readonly<Record<ConnectorSignIn["readiness"], CardFact>> = {
  needs_login: { icon: "key", text: "Profile needs sign-in", tone: "waiting" },
  declared_ready: { icon: "key", text: "Marked as signed in" },
  unchecked: { icon: "key", text: "Sign-in not checked" },
};

function facts(connector: ConnectorDetail, signIns: readonly ConnectorSignIn[]): CardFact[] {
  const where: CardFact = connector.transport.kind === "http" ? { icon: "globe", text: "Runs on a remote server" } : { icon: "screen", text: "Runs on your computer" };
  const approval: CardFact = { icon: "shield", text: connector.approval_required ? "Asks you before each call" : "Runs its tools without asking" };
  if (!connector.auth_profile_id) return [where, approval];
  const signIn = signIns.find((candidate) => candidate.id === connector.auth_profile_id);
  return [signIn ? SIGN_IN_FACTS[signIn.readiness] : { icon: "key", text: "Sign-in not set up", tone: "waiting" }, where, approval];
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
    const waitingCount = own.filter((call) => call.state === "awaiting_approval").length;
    return {
      id: connector.id,
      name: connector.label,
      toolCount: connector.allowed_tools.length,
      waitingCount,
      state: !connector.enabled ? "off" : waitingCount > 0 ? "waiting" : "on",
      facts: facts(connector, signIns),
      tools: connector.allowed_tools.map(toWords),
      calls: own.map(
        (call): CallView => ({ id: `${call.project_id}:${call.operation_id}`, tool: toWords(call.tool), detail: callDetail(call, projects, nowMs), state: CALL_STATES[call.state] }),
      ),
    };
  });
}
