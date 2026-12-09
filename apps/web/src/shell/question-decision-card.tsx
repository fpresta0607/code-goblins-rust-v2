import { useMemo, useState } from "react";
import { formatAge, questionCopy, questionDecision, questionOptionId, type Decision } from "../decision-queue";
import { QuestionCard } from "../ui/cards/question-card";
import { Artifact } from "./artifact";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";

type QuestionDecisionCardProps = {
  decision: Extract<Decision, { kind: "question" }>;
  pager: DecisionPager;
};

/** A question for the owner. Dismiss sends the controller's skip answer, so the asker is not left waiting. */
export function QuestionDecisionCard({ decision, pager }: QuestionDecisionCardProps) {
  const { decisions, crewSources } = useShell();
  const { question } = decision;
  const copy = useMemo(() => questionCopy(question.prompt), [question.prompt]);
  const [selectedId, setSelectedId] = useState<string | null>(question.recommended === null ? null : questionOptionId(question.recommended));
  const [otherText, setOtherText] = useState("");
  const summary = summarizeDecision(decision, crewSources);
  return (
    <QuestionCard
      data-feature="question-card"
      persona={summary.persona}
      asker={summary.title}
      age={formatAge(decision.createdAtMs, Date.now())}
      question={copy.question}
      notes={copy.notes}
      evidence={
        copy.evidence.length > 0 && (
          <div className="grid grid-cols-1 gap-3">
            {copy.evidence.map((widget, index) => (
              <Artifact key={index} widget={widget} projectId={question.project_id} />
            ))}
          </div>
        )
      }
      options={question.choices.map((label, index) => ({ id: questionOptionId(index), label, isRecommended: index === question.recommended }))}
      selectedId={selectedId}
      otherText={otherText}
      position={pager.position}
      total={pager.total}
      isBusy={decisions.busyId !== null}
      onSelect={setSelectedId}
      onOtherTextChange={setOtherText}
      onPositionChange={pager.onPositionChange}
      onDismiss={() => void decisions.answerQuestion(decision.id, question, { kind: "skip" })}
      onSend={() => {
        if (selectedId !== null) void decisions.answerQuestion(decision.id, question, questionDecision(selectedId, otherText));
      }}
    />
  );
}
