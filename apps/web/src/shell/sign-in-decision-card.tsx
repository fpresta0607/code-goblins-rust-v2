import { useRef, useState } from "react";
import { formatAge, type Decision } from "../decision-queue";
import { createSettingsClient } from "../settings-api";
import { AccountLine } from "../ui/cards/account-line";
import { CardFoot } from "../ui/cards/card-foot";
import { CardHeader } from "../ui/cards/card-header";
import { CardPager } from "../ui/cards/card-pager";
import { SignInStep } from "../ui/cards/sign-in-step";
import { DialogueFrame } from "../ui/dialogue-frame";
import { Keycap } from "../ui/keycap";
import { PendingSignIn } from "../ui/pending-sign-in";
import { signInEffect, type SignInAsk } from "../ui/sign-in-outcome";
import { errorMessage } from "../use-polled";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";
import { SigningInLink } from "./signing-in-link";
import { StatusLine } from "./status-line";

type SignInDecisionCardProps = {
  decision: Extract<Decision, { kind: "sign-in" }>;
  pager: DecisionPager;
};

export function SignInDecisionCard({ decision, pager }: SignInDecisionCardProps) {
  const { token, tiles, decisions } = useShell();
  const operations = useRef(new Map<string, string>());
  const [client] = useState(() => createSettingsClient(token));
  const [ask, setAsk] = useState<SignInAsk | null>(null);
  const [isSigningIn, setIsSigningIn] = useState(false);
  const [failure, setFailure] = useState("");
  const { card } = decision;
  const openTerminal = (sessionId: string) => tiles.open({ kind: "terminal", sessionId });
  const signIn = async (methodId?: string) => {
    if (isSigningIn) return;
    const scope = methodId ?? "";
    const operationId = operations.current.get(scope) ?? crypto.randomUUID();
    operations.current.set(scope, operationId);
    setIsSigningIn(true);
    setFailure("");
    try {
      const effect = signInEffect(await client.signInAgent(card.agent_id, operationId, methodId));
      operations.current.delete(scope);
      setAsk(effect.ask);
      if (effect.terminalId !== null) openTerminal(effect.terminalId);
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setIsSigningIn(false);
      decisions.refreshCards();
    }
  };
  const reason = ask?.kind === "refused" ? (ask.reason ?? card.reason) : card.reason;
  return (
    <DialogueFrame data-feature="sign-in-card">
      <CardHeader persona="general" state="waiting" title={card.agent_name} meta={formatAge(decision.createdAtMs, Date.now())} />
      {card.cause === "expired" && <StatusLine tone="danger" text="Sign-in expired" />}
      {reason && (
        <div data-speaker={card.agent_name}>
          <AccountLine harness={card.agent_id} name={<bdi>{card.agent_name}</bdi>} detail={<bdi className="block wrap-anywhere">{reason}</bdi>} />
        </div>
      )}
      {card.session_id ? (
        <PendingSignIn client={client} agentId={card.agent_id} agentName={card.agent_name} sessionId={card.session_id} isPlain={false} onOpenTerminal={openTerminal} onSettled={decisions.refreshCards} />
      ) : isSigningIn ? (
        <SigningInLink client={client} agentId={card.agent_id} agentName={card.agent_name} />
      ) : (
        ask?.kind === "choose" && <SignInStep agentName={card.agent_name} isBusy={isSigningIn} step={{ kind: "choose", methods: ask.methods, onChoose: (methodId) => void signIn(methodId) }} />
      )}
      {failure && <StatusLine tone="danger" text={failure} />}
      <CardFoot>
        {pager.total > 1 && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <span className="flex-1" />
        {ask?.kind !== "choose" && !card.session_id && (
          <Keycap icon="key" disabled={isSigningIn} onClick={() => void signIn()}>
            Sign in
          </Keycap>
        )}
      </CardFoot>
    </DialogueFrame>
  );
}
