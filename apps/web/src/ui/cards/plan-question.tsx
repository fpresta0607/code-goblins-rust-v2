import type { PlanQuestion as Question, QuestionOption } from "../../plan-notes";
import { joinClasses } from "../join-classes";
import { RadioOption } from "./radio-option";

type PlanQuestionProps = {
  question: Question;
  answerId: string | null;
  isMarked: boolean;
  onAnswer?: (option: QuestionOption) => void;
};

export function PlanQuestion({ question, answerId, isMarked, onAnswer }: PlanQuestionProps) {
  return (
    <div data-feature="plan-questions" className="grid gap-1 rounded-surface bg-sunk p-3">
      <p className="font-semibold">
        <span className={joinClasses(isMarked && "bg-waiting/30")}>{question.question}</span>
      </p>
      <div role="radiogroup" aria-label={question.question} className="grid gap-1 text-sm">
        {question.options.map((option) => (
          <RadioOption
            key={option.id}
            label={option.label}
            isChecked={option.id === answerId}
            note={option.id === question.recommended ? "recommended" : undefined}
            disabled={!onAnswer}
            onSelect={() => onAnswer?.(option)}
          />
        ))}
      </div>
    </div>
  );
}
