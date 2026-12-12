import type { HTMLAttributes, ReactNode, Ref } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { canSendAnswer, OTHER_OPTION_ID } from "../question-answer";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { CardPager } from "./card-pager";
import { RadioOption } from "./radio-option";

export type QuestionOption = { id: string; label: string; isRecommended?: boolean };
export type QuestionNote = { text: string; isStrong?: boolean };

type QuestionCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  persona: string;
  asker: string;
  age: string;
  question: string;
  notes: readonly QuestionNote[];
  evidence?: ReactNode;
  options: readonly QuestionOption[];
  selectedId: string | null;
  otherText: string;
  answerRef?: Ref<HTMLInputElement>;
  answerTools?: ReactNode;
  position: number;
  total: number;
  isBusy?: boolean;
  onSelect: (id: string) => void;
  onOtherTextChange: (text: string) => void;
  onPositionChange: (position: number) => void;
  onDismiss: () => void;
  onSend: () => void;
};

export function QuestionCard({
  persona,
  asker,
  age,
  question,
  notes,
  evidence,
  options,
  selectedId,
  otherText,
  answerRef,
  answerTools,
  position,
  total,
  isBusy = false,
  onSelect,
  onOtherTextChange,
  onPositionChange,
  onDismiss,
  onSend,
  "data-feature": feature,
}: QuestionCardProps) {
  return (
    <DialogueFrame data-feature={feature}>
      <CardHeader persona={persona} state="waiting" title={asker} meta={age} />
      <p className="text-md">{question}</p>
      {notes.length > 0 && (
        <ul className="grid list-disc gap-1 pl-4">
          {notes.map((note) => (
            <li key={note.text} className={note.isStrong ? "font-semibold" : undefined}>
              {note.text}
            </li>
          ))}
        </ul>
      )}
      {evidence}
      <div role="radiogroup" aria-label={question} className="grid gap-1">
        {options.map((option) => (
          <RadioOption
            key={option.id}
            label={option.label}
            note={option.isRecommended ? "recommended" : undefined}
            isChecked={selectedId === option.id}
            onSelect={() => onSelect(option.id)}
          />
        ))}
        <RadioOption label="Other" isChecked={selectedId === OTHER_OPTION_ID} onSelect={() => onSelect(OTHER_OPTION_ID)} />
        {selectedId === OTHER_OPTION_ID && (
          <div className="px-3">
            <input
              ref={answerRef}
              aria-label="Your answer"
              placeholder="Your answer"
              value={otherText}
              onChange={(event) => onOtherTextChange(event.target.value)}
              className="w-full rounded-control bg-sunk px-3 py-2 text-text placeholder:text-muted"
            />
            {answerTools}
          </div>
        )}
      </div>
      <CardFoot>
        {total > 1 && <CardPager index={position} total={total} onChange={onPositionChange} />}
        <span className="flex-1" />
        <IconButton icon="close" label="Dismiss" disabled={isBusy} onClick={onDismiss} />
        <Keycap icon="send" disabled={isBusy || !canSendAnswer(selectedId, otherText)} onClick={onSend}>
          Send decision
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
