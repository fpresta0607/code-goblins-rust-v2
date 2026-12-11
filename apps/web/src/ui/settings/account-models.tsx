import type { AgentDefaults, AgentModels } from "../../settings-api";
import { choiceName, modelHint, withDefault } from "../agent-models";
import { RadioOption } from "../cards/radio-option";
import { FactList, type CardFact } from "../cards/fact-list";
import { formatDay } from "../figure-format";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { SettingRow } from "../setting-row";
import { settingRow } from "../settings-sections";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";

type AccountModelsProps = {
  state: Loadable<AgentModels>;
  isBusy?: boolean;
  onSetDefaults?: (defaults: AgentDefaults) => void;
  onRefreshPrices?: () => void;
  onRetry: () => void;
};

function priceFacts(models: AgentModels): CardFact[] {
  const lines: CardFact[] = [];
  if (models.modes.length > 0) lines.push({ icon: "shield", text: models.modes.map((mode) => mode.name).join(", ") });
  if (models.price_list) lines.push({ icon: "clock", text: `Per million tokens, ${models.price_list.source}, ${formatDay(models.price_list.dated_ms)}` });
  return lines;
}

/** An account's models with context and price, the model and effort a new goblin starts on, and the price list's date. */
export function AccountModels({ state, isBusy = false, onSetDefaults, onRefreshPrices, onRetry }: AccountModelsProps) {
  return (
    <div className="flex gap-3 pb-2">
      <span className="mx-1 w-icon-lg flex-none" />
      <div className="grid min-w-0 flex-1 gap-2">
        <Loaded state={state} unavailable="Models are not reported yet" onRetry={onRetry}>
          {(models) => {
            const currency = models.price_list?.currency;
            const choose = (part: keyof AgentDefaults, value: string | null) => onSetDefaults?.(withDefault(models, part, value));
            const isLocked = isBusy || !onSetDefaults;
            const efforts = models.efforts.filter((effort) => models.settable_efforts.includes(effort.id));
            return (
              <>
                {models.models.length === 0 ? (
                  <StateLine kind="note" text="No models reported" />
                ) : (
                  <>
                    <SettingRow {...settingRow("agent-model")} onReset={models.defaults.model && !isLocked ? () => choose("model", null) : undefined}>
                      <span className="px-2 font-semibold wrap-anywhere">
                        <bdi>{choiceName(models.models, models.defaults.model)}</bdi>
                      </span>
                    </SettingRow>
                    <div role="radiogroup" aria-label="Models" className="grid gap-1">
                      {models.models.map((model) => (
                        <RadioOption
                          key={model.id}
                          label={<bdi>{model.name}</bdi>}
                          hint={modelHint(model, currency) || undefined}
                          isChecked={model.id === models.defaults.model}
                          disabled={isLocked}
                          onSelect={() => choose("model", model.id)}
                        />
                      ))}
                    </div>
                  </>
                )}
                {efforts.length > 0 && (
                  <>
                    <SettingRow {...settingRow("agent-effort")} onReset={models.defaults.effort && !isLocked ? () => choose("effort", null) : undefined}>
                      <span className="px-2 font-semibold">{choiceName(models.efforts, models.defaults.effort)}</span>
                    </SettingRow>
                    <div role="radiogroup" aria-label="Efforts" className="grid gap-1">
                      {efforts.map((effort) => (
                        <RadioOption
                          key={effort.id}
                          label={effort.name}
                          isChecked={effort.id === models.defaults.effort}
                          disabled={isLocked}
                          onSelect={() => choose("effort", effort.id)}
                        />
                      ))}
                    </div>
                  </>
                )}
                <FactList facts={priceFacts(models)} />
                {onRefreshPrices && (
                  <span>
                    <TextButton disabled={isBusy} onClick={onRefreshPrices}>
                      Refresh prices
                    </TextButton>
                  </span>
                )}
              </>
            );
          }}
        </Loaded>
      </div>
    </div>
  );
}
