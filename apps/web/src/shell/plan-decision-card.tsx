import { useEffect, useState } from "react";
import type { Decision } from "../decision-queue";
import { CardPager } from "../ui/cards/card-pager";
import { PlanReview, type PlanAnswer, type PlanNote } from "../ui/cards/plan-review";
import { joinClasses } from "../ui/join-classes";
import { errorMessage } from "../use-polled";
import { DECLINE_NOTE_MAX_BYTES, type PortfolioProposal } from "../workspace-api";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

type PlanDecisionCardProps = {
  decision: Extract<Decision, { kind: "plan" }>;
  pager: DecisionPager;
  failure: string;
};

/** A plan the CEO proposes: its quests on the left, the owner's notes on the right.
 * Approve and Decline record the owner's answer with the engine, which tells the CEO.
 * Send notes messages them to the conversation that proposed it and leaves the plan open. */
export function PlanDecisionCard({ decision, pager, failure }: PlanDecisionCardProps) {
  const { api, decisions, crewSources } = useShell();
  const { proposal: summaryRow } = decision;
  const [proposal, setProposal] = useState<PortfolioProposal | null>(null);
  const [loadError, setLoadError] = useState("");
  const [notes, setNotes] = useState<readonly PlanNote[]>([]);
  const [draft, setDraft] = useState("");
  const [declineNote, setDeclineNote] = useState<string | null>(null);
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
  const answer: PlanAnswer | undefined = summaryRow.state === "pending" ? undefined : { state: summaryRow.state, note: summaryRow.note };
  const isNoteTooLong = declineNote !== null && new TextEncoder().encode(declineNote.trim()).length > DECLINE_NOTE_MAX_BYTES;
  const notice = failure || (isNoteTooLong ? "That note is too long to send with a decline" : "");

  return (
    <div className="flex h-full min-h-0 flex-col">
      {pager.total > 1 && (
        <div className="flex flex-none items-center gap-1 px-6 pt-2">
          <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />
        </div>
      )}
      {notice && <StatusLine tone="danger" text={notice} className="flex-none px-6 pt-2" />}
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
          answer={answer}
          decline={{
            note: declineNote,
            onNoteChange: setDeclineNote,
            onConfirm: () => {
              if (declineNote !== null && !isNoteTooLong) void decisions.declinePlan(decision.id, summaryRow, declineNote);
            },
          }}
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
