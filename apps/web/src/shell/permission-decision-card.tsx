import { permissionChoices, type Decision } from "../decision-queue";
import { toWords } from "../stream-items";
import { RunCard } from "../ui/cards/run-card";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";

type PermissionDecisionCardProps = {
  decision: Extract<Decision, { kind: "permission" }>;
  pager: DecisionPager;
};

/** A goblin asks to run one tool call. Run allows it once, Skip rejects it once, and nothing is granted for later. */
export function PermissionDecisionCard({ decision, pager }: PermissionDecisionCardProps) {
  const { decisions, crewSources } = useShell();
  const { permission } = decision;
  const { allowIndex, rejectIndex } = permissionChoices(permission);
  const summary = summarizeDecision(decision, crewSources);
  return (
    <RunCard
      data-feature="permission-card"
      persona={summary.persona}
      asker={summary.title}
      command={permission.title}
      facts={[
        { icon: "wrench", text: toWords(permission.tool_kind) },
        { icon: "clock", text: `Expires ${new Date(permission.expires_at_ms).toLocaleTimeString()}` },
      ]}
      pager={pager.total > 1 ? pager : undefined}
      isBusy={decisions.busyId !== null}
      onCopy={() => void navigator.clipboard.writeText(permission.title)}
      onSkip={() => void decisions.decidePermission(decision.id, permission, rejectIndex)}
      onRun={allowIndex === null ? undefined : () => void decisions.decidePermission(decision.id, permission, allowIndex)}
    />
  );
}
