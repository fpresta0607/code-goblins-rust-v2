import type { SettingsClient } from "../settings-api";
import { SignInStep } from "../ui/cards/sign-in-step";
import { usePolled } from "../use-polled";

const LINK_POLL_MS = 2500;

type SigningInLinkProps = { client: SettingsClient; agentId: string; agentName: string };

export function SigningInLink({ client, agentId, agentName }: SigningInLinkProps) {
  const link = usePolled(async (signal) => (await client.signInLink(agentId, signal))?.url ?? null, LINK_POLL_MS);
  return <SignInStep agentName={agentName} step={{ kind: "link", url: link.value ?? null, failure: link.error }} />;
}
