import type { PlanMark, PlanQuestion as Question, QuestionOption } from "../../plan-notes";
import { joinClasses } from "../join-classes";
import { NoteNumber } from "./note-number";
import { RadioOption } from "./radio-option";

type PlanQuestionProps = {
  question: Question;
  answerId: string | null;
  mark: PlanMark | null;
  onAnswer?: (option: QuestionOption) => void;
  onGoToNote?: (number: number) => void;
};

export function PlanQuestion({ question, answerId, mark, onAnswer, onGoToNote }: PlanQuestionProps) {
  return (
    <div data-feature="plan-questions" className="grid gap-1 rounded-surface bg-sunk p-3">
      <p className="flex items-start justify-between gap-2 font-semibold">
        <span className={joinClasses(mark && "bg-waiting/30")}>{question.question}</span>
        {mark && <NoteNumber number={mark.number} isFocused={mark.isFocused} onPress={onGoToNote && (() => onGoToNote(mark.number))} className="mt-1" />}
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
