import { useState } from "react";
import type { DecisionModel } from "../../decision-model-api";
import { RadioOption } from "../cards/radio-option";
import { priceCurrency, priceWords } from "../decision-model-rules";
import { SettingRow } from "../setting-row";
import { settingRow } from "../settings-sections";

type ModelChoiceRowProps = { model: DecisionModel; isBusy: boolean; onChoose: (modelId: string | null) => void };

/** Automatic is the default, so a model the owner chose has a way back to it. */
export function ModelChoiceRow({ model, isBusy, onChoose }: ModelChoiceRowProps) {
  const [isOpen, setIsOpen] = useState(false);
  const currency = priceCurrency(model);
  const current = model.model;
  const isAutomatic = !current?.is_owner_choice;
  const detail = current
    ? [priceWords(current, currency), isAutomatic ? "automatic" : null, current.is_over_ceiling ? "over the ceiling" : null].filter((part) => part !== null).join(", ")
    : undefined;
  const canChoose = model.choices.length > 0;
  const shown = (
    <span className="grid min-w-0 text-right">
      <span className="font-semibold wrap-anywhere">{current ? <bdi>{current.name}</bdi> : "No model"}</span>
      {detail && <span className="text-xs text-muted">{detail}</span>}
    </span>
  );
  return (
    <>
      <SettingRow {...settingRow("decision-model-choice")} onReset={isAutomatic || isBusy ? undefined : () => onChoose(null)}>
        {canChoose ? (
          <button
            type="button"
            aria-expanded={isOpen}
            onClick={() => setIsOpen((open) => !open)}
            className="min-h-control-md min-w-0 rounded-control px-2 py-1 transition-colors hover:bg-tint aria-expanded:bg-tint motion-reduce:transition-none"
          >
            {shown}
          </button>
        ) : (
          <span className="min-w-0 px-2">{shown}</span>
        )}
      </SettingRow>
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
