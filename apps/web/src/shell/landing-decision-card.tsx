import type { Decision } from "../decision-queue";
import { LandingCard } from "../ui/cards/landing-card";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { landingCardView } from "./merge-train-model";
import { useShell } from "./shell-context";

type LandingDecisionCardProps = {
  decision: Extract<Decision, { kind: "landing" }>;
  pager: DecisionPager;
  tileId: string;
};

export function LandingDecisionCard({ decision, pager, tileId }: LandingDecisionCardProps) {
  const { crewSources, mergeTrains, tiles } = useShell();
  const { landing } = decision;
  const project = crewSources.projects.find((candidate) => candidate.id === landing.projectId)?.name ?? landing.projectId;
  const view = landingCardView(landing, summarizeDecision(decision, crewSources).persona, project, Date.now());
  const { removal } = mergeTrains;
  return (
    <LandingCard
      view={view}
      pager={pager.total > 1 ? pager : undefined}
      isRemoving={removal.busyEntryId === view.entryId}
      failure={removal.failure?.entryId === view.entryId ? removal.failure.message : null}
      onOpenQuest={() => tiles.open({ kind: "quests", questId: view.taskId }, tileId)}
      onRemove={() => mergeTrains.remove(view.entryId)}
    />
  );
}
