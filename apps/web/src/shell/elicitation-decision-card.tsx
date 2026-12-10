import { useState } from "react";
import { formatAge, type Decision } from "../decision-queue";
import type { ElicitationAnswer } from "../owner-cards-api";
import { AccountLine } from "../ui/cards/account-line";
import { CardFoot } from "../ui/cards/card-foot";
import { CardHeader } from "../ui/cards/card-header";
import { CardPager } from "../ui/cards/card-pager";
import { FactList } from "../ui/cards/fact-list";
import { SignInLinkRow } from "../ui/cards/sign-in-link-row";
import { DialogueFrame } from "../ui/dialogue-frame";
import { SecretField } from "../ui/secret-field";
import { TextButton } from "../ui/text-button";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";

type ElicitationDecisionCardProps = {
  decision: Extract<Decision, { kind: "elicitation" }>;
  pager: DecisionPager;
};

export function ElicitationDecisionCard({ decision, pager }: ElicitationDecisionCardProps) {
  const { decisions } = useShell();
  const [field, setField] = useState(0);
  const { card } = decision;
  const isBusy = decisions.busyId !== null;
  const answer = (given: ElicitationAnswer) => {
    setField((current) => current + 1);
    void decisions.answerElicitation(decision.id, card, given);
  };
  return (
    <DialogueFrame data-feature="elicitation-card">
      <CardHeader persona="general" state="waiting" title={card.agent_name} meta={formatAge(decision.createdAtMs, Date.now())} />
      {card.message && (
        <div data-speaker={card.agent_name}>
          <AccountLine harness={card.agent_id} name={<bdi>{card.agent_name}</bdi>} detail={<bdi className="block wrap-anywhere">{card.message}</bdi>} />
        </div>
      )}
      {card.ask.kind === "field" ? (
        <>
          <FactList facts={[{ icon: "edit", text: <bdi className="min-w-0 wrap-anywhere">{card.ask.label}</bdi> }]} />
          <SecretField key={field} label="Answer" shouldFocus={false} isBusy={isBusy} onSubmit={(value) => answer({ action: "accept", value })} onCancel={() => answer({ action: "cancel" })} />
        </>
      ) : (
        <>
          <FactList facts={[{ icon: "external", text: <bdi className="min-w-0 font-mono text-xs wrap-anywhere">{card.ask.url}</bdi> }]} />
          <ol aria-label="Address" className="grid gap-1">
            <SignInLinkRow url={card.ask.url} number={1} onOpen={() => answer({ action: "accept" })} />
          </ol>
        </>
      )}
      <CardFoot>
        {pager.total > 1 && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <span className="flex-1" />
        {card.ask.kind === "address" && (
          <TextButton disabled={isBusy} onClick={() => answer({ action: "cancel" })}>
            Cancel
          </TextButton>
        )}
        <TextButton disabled={isBusy} onClick={() => answer({ action: "decline" })}>
          Decline
        </TextButton>
      </CardFoot>
    </DialogueFrame>
  );
}
