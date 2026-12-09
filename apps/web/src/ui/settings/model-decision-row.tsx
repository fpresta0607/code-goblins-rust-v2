import { Icon, type IconName } from "../../Icon";
import type { Decision } from "../../decision-model-api";
import { AccountLine } from "../cards/account-line";
import { decisionLine } from "../decision-reasons";
import { PhraseText } from "../phrase-text";

const OUTCOME_ICONS: Readonly<Record<Decision["outcome"], IconName>> = { answered: "check", abstained: "question", failed: "warning", uncertain: "question", not_asked: "minus" };

export function ModelDecisionRow({ decision }: { decision: Decision }) {
  return (
    <AccountLine
      lead={<Icon name={OUTCOME_ICONS[decision.outcome]} className="mx-1 size-icon-lg text-muted" />}
      name={<bdi>{decision.item}</bdi>}
      detail={<PhraseText phrase={decisionLine(decision)} />}
    />
  );
}
