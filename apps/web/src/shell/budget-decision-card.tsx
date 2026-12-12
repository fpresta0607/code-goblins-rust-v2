import { formatAge, type Decision } from "../decision-queue";
import { CardFoot } from "../ui/cards/card-foot";
import { CardHeader } from "../ui/cards/card-header";
import { CardPager } from "../ui/cards/card-pager";
import { FactList } from "../ui/cards/fact-list";
import { DialogueFrame } from "../ui/dialogue-frame";
import { TextButton } from "../ui/text-button";
import { projectTitle, summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";

type BudgetDecisionCardProps = {
  decision: Extract<Decision, { kind: "budget" }>;
  pager: DecisionPager;
  tileId: string;
};

export function BudgetDecisionCard({ decision, pager, tileId }: BudgetDecisionCardProps) {
  const { crewSources, tiles } = useShell();
  const { card } = decision;
  const summary = summarizeDecision(decision, crewSources);
  return (
    <DialogueFrame data-feature="budget-card" role="group" aria-label={`${summary.detail}: ${card.title}`}>
      <CardHeader persona={summary.persona} state="waiting" title={summary.title} meta={formatAge(decision.createdAtMs, Date.now())} />
      <p className="font-semibold">{summary.detail}</p>
      <p className="wrap-anywhere">{card.why}</p>
      <FactList
        facts={[
          { icon: "folder", text: <bdi className="min-w-0 wrap-anywhere">{projectTitle(card.project_id, crewSources)}</bdi> },
          { icon: "refresh", text: `${card.repairs} ${card.repairs === 1 ? "repair" : "repairs"} used${card.tier ? `, ${card.tier} checking` : ""}` },
        ]}
      />
      <CardFoot>
        {pager.total > 1 && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <TextButton onClick={() => tiles.open({ kind: "quests", questId: card.task_id }, tileId)}>Open quest</TextButton>
      </CardFoot>
    </DialogueFrame>
  );
}
