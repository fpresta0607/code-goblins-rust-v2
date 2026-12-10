import { formatAge, type Decision } from "../decision-queue";
import { isCleanEnd } from "../owner-cards-api";
import { CommandCard } from "../ui/cards/command-card";
import { projectTitle, speakerOf, summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { limitText, runStatus } from "./run-model";
import { useShell } from "./shell-context";

type RunDecisionCardProps = {
  decision: Extract<Decision, { kind: "run" }>;
  pager: DecisionPager;
};

export function RunDecisionCard({ decision, pager }: RunDecisionCardProps) {
  const { decisions, crewSources, tiles } = useShell();
  const { card } = decision;
  const sessionId = card.session_id;
  const summary = summarizeDecision(decision, crewSources);
  const isBusy = decisions.busyId !== null;
  const openTerminal = (sessionId: string) => tiles.open({ kind: "terminal", sessionId });
  const isOver = card.state === "declined" || card.state === "uncertain" || (card.state === "ended" && !isCleanEnd(card));
  const run = async (sendsOutput: boolean) => {
    const pressed = await decisions.runCommand(decision.id, card, sendsOutput);
    if (pressed?.kind === "run" && pressed.session_id && pressed.state !== "ended") openTerminal(pressed.session_id);
  };
  return (
    <CommandCard
      data-feature="run-card"
      persona={summary.persona}
      asker={summary.title}
      speaker={speakerOf(card.asked_by, crewSources).name}
      meta={formatAge(decision.createdAtMs, Date.now())}
      program={card.program}
      argv={card.argv}
      place={projectTitle(card.project_id, crewSources)}
      folder={card.folder}
      why={card.why}
      changes={card.changes}
      notice={card.notice}
      limit={limitText(card)}
      status={runStatus(card)}
      lines={card.lines}
      note={card.note}
      pager={pager.total > 1 ? pager : undefined}
      isBusy={isBusy}
      canSendOutput={!card.needs_typing}
      onRun={card.state === "waiting" ? (sendsOutput) => void run(sendsOutput) : undefined}
      onDecline={card.state === "waiting" || card.state === "starting" ? (note) => void decisions.declineRun(decision.id, card, note) : undefined}
      onDone={isOver ? () => void decisions.putRunAway(decision.id, card) : undefined}
      onTerminal={sessionId && (card.state === "running" || card.state === "starting" || isOver) ? () => openTerminal(sessionId) : undefined}
    />
  );
}
