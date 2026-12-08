import { useEffect, useState } from "react";
import type { Decision } from "../decision-queue";
import { CardPager } from "../ui/cards/card-pager";
import { PlanReview, type PlanNote } from "../ui/cards/plan-review";
import { joinClasses } from "../ui/join-classes";
import { errorMessage } from "../use-polled";
import type { PortfolioProposal } from "../workspace-api";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

type PlanDecisionCardProps = {
  decision: Extract<Decision, { kind: "plan" }>;
  pager: DecisionPager;
};

/** A plan the CEO proposes: its quests on the left, the owner's notes on the right.
 * Approve submits the plan as proposed; Send notes messages them to the conversation that proposed it. */
export function PlanDecisionCard({ decision, pager }: PlanDecisionCardProps) {
  const { api, decisions, crewSources } = useShell();
  const { proposal: summaryRow } = decision;
  const [proposal, setProposal] = useState<PortfolioProposal | null>(null);
  const [loadError, setLoadError] = useState("");
  const [notes, setNotes] = useState<readonly PlanNote[]>([]);
  const [draft, setDraft] = useState("");
  const [target, setTarget] = useState(summaryRow.title);

  useEffect(() => {
    let isCurrent = true;
    api.portfolioProposal(summaryRow.id).then(
      (loaded) => {
        if (isCurrent) setProposal(loaded);
      },
      (error: unknown) => {
        if (isCurrent) setLoadError(errorMessage(error));
      },
    );
    return () => {
      isCurrent = false;
    };
  }, [api, summaryRow.id]);

  const projectName = (projectId: string) => crewSources.projects.find((project) => project.id === projectId)?.name ?? projectId;
  const summary = summarizeDecision(decision, crewSources);
  const sendNotes = async () => {
    const lines = notes.map((note) => `- ${note.target}: ${note.text}`);
    const wasSent = await decisions.sendPlanNotes(decision.id, summaryRow, [`Notes on the plan "${summaryRow.title}":`, ...lines].join("\n"));
    if (wasSent) setNotes([]);
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {pager.total > 1 && (
        <div className="flex flex-none items-center gap-1 px-6 pt-2">
          <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />
        </div>
      )}
      <div className="min-h-0 flex-1">
      <PlanReview
        persona={summary.persona}
        asker={summary.persona === "ceo" ? "The CEO proposes this plan" : "A goblin proposes this plan"}
        title={summaryRow.title}
        document={
          <>
            {!proposal && <StatusLine text={loadError || "Opening the plan"} tone={loadError ? "danger" : "muted"} />}
            {proposal && (
              <ol className="grid gap-1">
                {proposal.spec.nodes.map((node) => (
                  <li key={node.id}>
                    <button
                      type="button"
                      aria-pressed={target === node.task.title}
                      onClick={() => setTarget(node.task.title)}
                      className={joinClasses(
                        "grid w-full gap-1 rounded-control p-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
                        target === node.task.title && "bg-tint",
                      )}
                    >
                      <span className="font-semibold">{node.task.title}</span>
                      <span className="text-xs text-muted">{projectName(node.task.project_id)}</span>
                      <span className="text-sm">{node.task.instruction}</span>
                    </button>
                  </li>
                ))}
              </ol>
            )}
          </>
        }
        notes={notes}
        draft={draft}
        isBusy={decisions.busyId !== null || !proposal}
        onDraftChange={setDraft}
        onAddNote={() => {
          setNotes((current) => [...current, { target, text: draft.trim() }]);
          setDraft("");
        }}
        onApprove={() => void decisions.approvePlan(decision.id, summaryRow)}
        onSendNotes={() => void sendNotes()}
      />
      </div>
    </div>
  );
}
