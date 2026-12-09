import type { Decision } from "../decision-queue";
import { AlertToast } from "../ui/alert-toast";
import { summarizeDecision } from "./decision-copy";
import { useShell } from "./shell-context";

type DecisionAlertProps = {
  decision: Decision;
  onDismiss: () => void;
};

/** The one alert for a card that arrived while the Command Center was closed. */
export function DecisionAlert({ decision, onDismiss }: DecisionAlertProps) {
  const { crewSources, openCommandCenter } = useShell();
  const summary = summarizeDecision(decision, crewSources);
  return <AlertToast data-feature="alert" persona={summary.persona} state="waiting" title={summary.title} detail={summary.detail} onOpen={openCommandCenter} onDismiss={onDismiss} />;
}
