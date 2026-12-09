import type { AgentSignInStatus, InstalledAgent, SignInMethod, SignInReply } from "../settings-api.ts";

export type SignInAsk = { kind: "choose"; methods: readonly SignInMethod[] } | { kind: "refused"; reason: string | null };

export type SignInStepState = { kind: "pending"; sessionId: string } | SignInAsk;

export type SignInEffect = { ask: SignInAsk | null; terminalId: string | null };

export function signInEffect(reply: SignInReply): SignInEffect {
  switch (reply.sign_in.outcome) {
    case "signed_in":
      return { ask: null, terminalId: null };
    case "terminal_started":
      return { ask: null, terminalId: reply.sign_in.session_id };
    case "choose_method":
      return { ask: { kind: "choose", methods: reply.methods }, terminalId: null };
    case "not_signed_in":
      return { ask: { kind: "refused", reason: reply.agent.reason?.message.trim() || null }, terminalId: null };
  }
}

export function signInStep(agent: Pick<InstalledAgent, "state" | "sign_in">, ask: SignInAsk | undefined): SignInStepState | null {
  if (agent.sign_in) return { kind: "pending", sessionId: agent.sign_in.session_id };
  return agent.state === "needs_sign_in" ? (ask ?? null) : null;
}

export function isSignInOver(status: AgentSignInStatus): boolean {
  return status.state === "ready" || status.sign_in === null;
}

export function linkHost(url: string): string {
  return new URL(url).host;
}
