import { useRef, useState, type ReactNode } from "react";
import type { InstalledAgent, SettingsClient } from "../settings-api";
import { SigningInLink } from "../shell/signing-in-link";
import { SignInStep } from "./cards/sign-in-step";
import { PendingSignIn } from "./pending-sign-in";
import { signInEffect, signInStep, type SignInAsk } from "./sign-in-outcome";

type AgentSignInSources = {
  client: SettingsClient;
  agents: readonly InstalledAgent[];
  isBusy: boolean;
  press: (key: string, send: (operationId: string) => Promise<void>) => void;
  reloadAgents: () => void;
  openTerminal: (sessionId: string) => void;
  isPlain?: boolean;
};

export function useAgentSignIn({ client, agents, isBusy, press, reloadAgents, openTerminal, isPlain = false }: AgentSignInSources) {
  const [signingIn, setSigningIn] = useState<string | null>(null);
  const [asks, setAsks] = useState<ReadonlyMap<string, SignInAsk>>(() => new Map());
  const latestOpenTerminal = useRef(openTerminal);
  latestOpenTerminal.current = openTerminal;

  const signIn = (agentId: string, methodId?: string) =>
    press(methodId === undefined ? `sign-in:${agentId}` : `sign-in:${agentId}:${methodId}`, async (operationId) => {
      setSigningIn(agentId);
      const reply = await client.signInAgent(agentId, operationId, methodId).finally(() => setSigningIn(null));
      const effect = signInEffect(reply);
      setAsks((current) => {
        const next = new Map(current);
        if (effect.ask) next.set(agentId, effect.ask);
        else next.delete(agentId);
        return next;
      });
      if (effect.terminalId !== null) latestOpenTerminal.current(effect.terminalId);
      reloadAgents();
    });

  const steps: Record<string, ReactNode> = {};
  for (const agent of agents) {
    const step = signInStep(agent, asks.get(agent.id));
    if (signingIn === agent.id) {
      steps[agent.id] = <SigningInLink client={client} agentId={agent.id} agentName={agent.name} />;
    } else if (step?.kind === "pending") {
      steps[agent.id] = (
        <PendingSignIn
          key={step.sessionId}
          client={client}
          agentId={agent.id}
          agentName={agent.name}
          sessionId={step.sessionId}
          isPlain={isPlain}
          onOpenTerminal={(sessionId) => latestOpenTerminal.current(sessionId)}
          onSettled={reloadAgents}
        />
      );
    } else if (step?.kind === "choose") {
      steps[agent.id] = <SignInStep agentName={agent.name} isBusy={isBusy} step={{ kind: "choose", methods: step.methods, onChoose: (methodId) => signIn(agent.id, methodId) }} />;
    } else if (step?.kind === "refused") {
      steps[agent.id] = <SignInStep agentName={agent.name} isBusy={isBusy} step={{ kind: "refused", reason: isPlain ? null : step.reason, onSignIn: () => signIn(agent.id) }} />;
    }
  }
  return { signIn, steps };
}
