import { useState } from "react";
import { Icon } from "../../Icon";
import type { DecisionModel } from "../../decision-model-api";
import { AccountLine } from "../cards/account-line";
import { RadioOption } from "../cards/radio-option";
import { priceCurrency, priceWords } from "../decision-model-rules";

type ModelChoiceRowProps = { model: DecisionModel; isBusy: boolean; onChoose: (modelId: string | null) => void };

export function ModelChoiceRow({ model, isBusy, onChoose }: ModelChoiceRowProps) {
  const [isOpen, setIsOpen] = useState(false);
  const currency = priceCurrency(model);
  const current = model.model;
  const isAutomatic = !current?.is_owner_choice;
  const detail = current
    ? [priceWords(current, currency), isAutomatic ? "automatic" : null, current.is_over_ceiling ? "over the ceiling" : null].filter((part) => part !== null).join(", ")
    : undefined;
  const canChoose = model.choices.length > 0;
  return (
    <>
      <AccountLine
        lead={<Icon name="spark" className="mx-1 size-icon-lg text-muted" />}
        name={current ? <bdi>{current.name}</bdi> : "No model"}
        detail={detail}
        onSelect={canChoose ? () => setIsOpen((open) => !open) : undefined}
        isOpen={canChoose ? isOpen : undefined}
      />
      {canChoose && isOpen && (
        <div role="radiogroup" aria-label="Decision model's model" className="grid gap-1">
          <RadioOption label="Automatic" hint="cheapest under the ceiling" isChecked={isAutomatic} disabled={isBusy} onSelect={() => onChoose(null)} />
          {model.choices.map((choice) => (
            <RadioOption
              key={choice.id}
              label={<bdi>{choice.name}</bdi>}
              hint={choice.is_over_ceiling ? `${priceWords(choice, currency)}, over the ceiling` : priceWords(choice, currency)}
              isChecked={choice.is_owner_choice}
              disabled={isBusy}
              onSelect={() => onChoose(choice.id)}
            />
          ))}
        </div>
      )}
    </>
  );
}
