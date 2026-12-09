import { Icon } from "../../Icon";
import { AccountLine } from "../cards/account-line";
import { FactList, type CardFact } from "../cards/fact-list";
import { NameText } from "../name-text";
import { PhraseText } from "../phrase-text";
import { RadarChart } from "../radar-chart";
import { RadarLegend } from "../radar-legend";
import type { StageRouteView } from "../quest-route-rules";

type RouteStageProps = { stage: StageRouteView; isOpen: boolean; onToggle: () => void };

export function RouteStage({ stage, isOpen, onToggle }: RouteStageProps) {
  const facts: CardFact[] = [
    { icon: "repo", text: <NameText name={stage.agent} /> },
    { icon: "next", text: <span className="wrap-anywhere"><PhraseText phrase={stage.fallback} /></span> },
    ...(stage.reason === null ? [] : [{ icon: "comment" as const, text: <bdi className="wrap-anywhere">{stage.reason}</bdi> }]),
    ...(stage.unknown === null ? [] : [{ icon: "question" as const, text: <span className="wrap-anywhere"><PhraseText phrase={stage.unknown} /></span> }]),
  ];
  return (
    <>
      <AccountLine lead={<Icon name="list" className="mx-1 size-icon-lg text-muted" />} name={stage.name} detail={<PhraseText phrase={stage.detail} />} onSelect={onToggle} isOpen={isOpen} />
      {isOpen && (
        <div data-feature="quest-route-stage" className="grid gap-3 px-2 pb-2">
          {stage.radar ? (
            <div className="grid w-full max-w-route gap-2">
              <RadarChart {...stage.radar} />
              <RadarLegend modelName={stage.model} />
            </div>
          ) : (
            <p className="text-xs text-muted wrap-anywhere">{stage.needs}</p>
          )}
          <FactList facts={facts} />
        </div>
      )}
    </>
  );
}
