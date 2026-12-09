import { useId } from "react";
import { Icon, type IconName } from "../Icon";
import { joinClasses } from "./join-classes";

type Choice<Value> = { value: Value; label: string };

export type TwoChoices<Value> = readonly [Choice<Value>, Choice<Value>];

export const OFF_ON: TwoChoices<boolean> = [
  { value: false, label: "Off" },
  { value: true, label: "On" },
];

type ChoiceRowProps<Value> = {
  icon: IconName;
  label: string;
  choices: TwoChoices<Value>;
  value: Value;
  onChoose: (value: Value) => void;
};

export function ChoiceRow<Value>({ icon, label, choices, value, onChoose }: ChoiceRowProps<Value>) {
  const labelId = useId();
  return (
    <div className="flex min-h-control-lg items-center gap-3">
      <Icon name={icon} className="mx-1 size-icon-lg flex-none text-muted" />
      <span id={labelId} className="min-w-0 flex-1 leading-snug font-semibold">
        {label}
      </span>
      <div role="radiogroup" aria-labelledby={labelId} className="flex flex-none gap-1">
        {choices.map((choice) => {
          const isChosen = choice.value === value;
          return (
            <button
              key={choice.label}
              type="button"
              role="radio"
              aria-checked={isChosen}
              onClick={() => {
                if (!isChosen) onChoose(choice.value);
              }}
              className={joinClasses(
                "h-control-md rounded-control px-2 font-medium transition-colors hover:bg-tint hover:text-text motion-reduce:transition-none",
                isChosen ? "bg-tint" : "text-muted",
              )}
            >
              {choice.label}
            </button>
          );
        })}
      </div>
    </div>
  );
}
