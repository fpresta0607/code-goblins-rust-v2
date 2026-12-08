import type { GoblinContext } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { contextFigures } from "../context-meter";
import { formatMoney } from "../figure-format";
import { Goblin } from "../goblin";
import { ContextGauge } from "./context-gauge";
import { ContextMeter } from "./context-meter";

type GoblinContextRowProps = {
  context: GoblinContext;
  isOpen: boolean;
  onToggle: () => void;
  onCompact?: () => void;
};

/** One goblin's context: its quest, its gauge, and on click what fills it and when it will compact. */
export function GoblinContextRow({ context, isOpen, onToggle, onCompact }: GoblinContextRowProps) {
  return (
    <>
      <AccountLine
        lead={<Goblin persona={context.persona} state="idle" size="sm" className="mx-1" />}
        name={context.quest}
        detail={[context.goblin_name, contextFigures(context).fill, ...(context.cost ? [formatMoney(context.cost.amount, context.cost.currency)] : [])].join(", ")}
        onSelect={onToggle}
        isOpen={isOpen}
      >
        <ContextGauge context={context} />
      </AccountLine>
      {isOpen && (
        <div className="py-2">
          <ContextMeter context={context} onCompact={onCompact} />
        </div>
      )}
    </>
  );
}
