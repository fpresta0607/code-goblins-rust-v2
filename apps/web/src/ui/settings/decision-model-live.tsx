import { useMemo } from "react";
import { createDecisionModelClient } from "../../decision-model-api";
import { DecisionModelSection } from "./decision-model-section";
import { useDecisionModel } from "./use-decision-model";

export function DecisionModelLive({ token }: { token: string }) {
  const client = useMemo(() => createDecisionModelClient(token), [token]);
  const decisionModel = useDecisionModel(client);
  return <DecisionModelSection {...decisionModel} />;
}
