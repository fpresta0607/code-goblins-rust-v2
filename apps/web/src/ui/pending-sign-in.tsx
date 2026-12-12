import { useEffect, useRef } from "react";
import type { SettingsClient } from "../settings-api";
import { usePolled } from "../use-polled";
import { SignInStep } from "./cards/sign-in-step";
import { isSignInOver } from "./sign-in-outcome";

const SIGN_IN_POLL_MS = 2500;

type PendingSignInProps = {
  client: SettingsClient;
  agentId: string;
  agentName: string;
  sessionId: string;
  isPlain: boolean;
  onOpenTerminal: (sessionId: string) => void;
  onSettled: () => void;
};

export function PendingSignIn({ client, agentId, agentName, sessionId, isPlain, onOpenTerminal, onSettled }: PendingSignInProps) {
  const link = usePolled(async (signal) => ({ url: (await client.signInLink(agentId, signal))?.url ?? null }), SIGN_IN_POLL_MS);
  const status = usePolled((signal) => client.agentSignInStatus(agentId, signal), SIGN_IN_POLL_MS);
  const isOver = status.value !== null && isSignInOver(status.value);
  const settle = useRef(onSettled);
  settle.current = onSettled;
  useEffect(() => {
    if (isOver) settle.current();
  }, [isOver]);
  if (isOver) return null;
  const failure = link.error || status.error;
  return (
    <SignInStep
      agentName={agentName}
      step={{ kind: "pending", url: link.value?.url ?? null, failure: isPlain && failure ? "Sign-in cannot be checked" : failure, onOpenTerminal: () => onOpenTerminal(sessionId) }}
    />
  );
}
