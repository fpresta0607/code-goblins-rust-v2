import { DecisionModelSection } from "../ui/settings/decision-model-section";
import { useDecisionModelSettings } from "./use-decision-model-settings";

export function DecisionModelSettings() {
  return <DecisionModelSection {...useDecisionModelSettings()} />;
}
