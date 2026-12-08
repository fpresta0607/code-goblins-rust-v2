import type { AgentModels } from "../../settings-api";
import { FactList, type CardFact } from "../cards/fact-list";
import { formatDay, formatMoney, formatTokens } from "../figure-format";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";

type Model = AgentModels["models"][number];

function priceText(model: Model, currency: string | undefined): string {
  if (!currency) return "";
  const parts: string[] = [];
  if (model.input_price !== undefined) parts.push(`${formatMoney(model.input_price, currency)} in`);
  if (model.output_price !== undefined) parts.push(`${formatMoney(model.output_price, currency)} out`);
  return parts.join(", ");
}

function facts(models: AgentModels): CardFact[] {
  const lines: CardFact[] = [];
  if (models.modes.length > 0) lines.push({ icon: "shield", text: models.modes.map((mode) => mode.name).join(", ") });
  if (models.efforts.length > 0) lines.push({ icon: "gauge", text: models.efforts.map((effort) => effort.name).join(", ") });
  if (models.price_list) lines.push({ icon: "clock", text: `Per million tokens, ${models.price_list.source}, ${formatDay(models.price_list.dated_ms)}` });
  return lines;
}

/** What an agent reported for one account: its models with context size and price where known, its modes and its effort levels. */
export function AccountModels({ state, onRetry }: { state: Loadable<AgentModels>; onRetry: () => void }) {
  return (
    <div className="flex gap-3 pb-2">
      <span className="mx-1 w-icon-lg flex-none" />
      <div className="grid min-w-0 flex-1 gap-2">
        <Loaded state={state} unavailable="Models are not reported yet" onRetry={onRetry}>
          {(models) => (
            <>
              {models.models.length === 0 ? (
                <StateLine kind="note" text="No models reported" />
              ) : (
                <ul aria-label="Models" className="grid grid-bars gap-x-3 gap-y-1">
                  {models.models.map((model) => (
                    <li key={model.id} className="col-span-3 grid grid-cols-subgrid items-baseline">
                      <span className="font-medium">{model.name}</span>
                      <span className="text-xs text-muted">{model.context_tokens === undefined ? "" : formatTokens(model.context_tokens)}</span>
                      <span className="text-xs text-muted">{priceText(model, models.price_list?.currency)}</span>
                    </li>
                  ))}
                </ul>
              )}
              <FactList facts={facts(models)} />
            </>
          )}
        </Loaded>
      </div>
    </div>
  );
}
