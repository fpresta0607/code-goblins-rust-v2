import { useState } from "react";
import { formatAge, type Decision } from "../decision-queue";
import { createSettingsClient } from "../settings-api";
import { AccountLine } from "../ui/cards/account-line";
import { CardFoot } from "../ui/cards/card-foot";
import { CardHeader } from "../ui/cards/card-header";
import { CardPager } from "../ui/cards/card-pager";
import { FactList } from "../ui/cards/fact-list";
import { DialogueFrame } from "../ui/dialogue-frame";
import { Goblin } from "../ui/goblin";
import { SecretField } from "../ui/secret-field";
import { TextButton } from "../ui/text-button";
import { errorMessage } from "../use-polled";
import { projectTitle, speakerOf, summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

type KeyDecisionCardProps = {
  decision: Extract<Decision, { kind: "key" }>;
  pager: DecisionPager;
};

export function KeyDecisionCard({ decision, pager }: KeyDecisionCardProps) {
  const { token, crewSources, decisions } = useShell();
  const [client] = useState(() => createSettingsClient(token));
  const [field, setField] = useState(0);
  const [isSaving, setIsSaving] = useState(false);
  const [isSaved, setIsSaved] = useState(false);
  const [failure, setFailure] = useState("");
  const { card } = decision;
  const summary = summarizeDecision(decision, crewSources);
  const speaker = speakerOf(card.asked_by, crewSources);
  const named = card.need.kind === "provider_key" ? card.need.provider_name : card.need.variable;
  const save = async (secret: string) => {
    setIsSaving(true);
    setFailure("");
    try {
      if (card.need.kind === "provider_key") await client.saveKey(card.need.provider, secret);
      else await client.setVariable({ kind: "project", project_id: card.project_id }, card.need.variable, { is_secret: true, value: secret, agent_ids: card.need.agent_ids });
      setIsSaved(true);
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setIsSaving(false);
      setField((current) => current + 1);
      decisions.refreshCards();
    }
  };
  return (
    <DialogueFrame data-feature="key-card">
      <CardHeader persona={summary.persona} state="waiting" title={summary.title} meta={formatAge(decision.createdAtMs, Date.now())} />
      <FactList
        facts={[
          { icon: "key", text: <bdi className="min-w-0 font-semibold wrap-anywhere">{named}</bdi> },
          { icon: "folder", text: <bdi className="min-w-0 wrap-anywhere">{projectTitle(card.project_id, crewSources)}</bdi> },
          { icon: "send", text: <bdi className="min-w-0 wrap-anywhere">{card.receives}</bdi> },
        ]}
      />
      <div data-speaker={speaker.name}>
        <AccountLine lead={<Goblin persona={speaker.persona} state="idle" size="sm" />} name={<bdi>{speaker.name}</bdi>} detail={<bdi className="block wrap-anywhere">{card.why}</bdi>} />
      </div>
      {isSaved ? <StatusLine text="Saved" /> : <SecretField key={field} label="Key" shouldFocus={false} isBusy={isSaving} onSubmit={(secret) => void save(secret)} onCancel={() => setField((current) => current + 1)} />}
      {failure && <StatusLine tone="danger" text={failure} />}
      <CardFoot>
        {pager.total > 1 && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <span className="flex-1" />
        <TextButton disabled={isSaving || decisions.busyId !== null} onClick={() => void decisions.declineKey(decision.id, card)}>
          Decline
        </TextButton>
      </CardFoot>
    </DialogueFrame>
  );
}
