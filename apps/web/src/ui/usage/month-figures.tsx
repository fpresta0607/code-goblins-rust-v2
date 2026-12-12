import type { UsageReport } from "../../settings-api";
import { formatMoney, formatShare } from "../figure-format";
import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import { StatGroup } from "../stream/stat-group";
import { actionRows, isNothingUsed, keyRows, planRows, totalSpend } from "../usage-figures";
import { MeteredGroup } from "./metered-group";

/** This month's spend and use: each plan against its limit, each per-use key in money, and GitHub Actions by repository. */
export function MonthFigures({ report, now }: { report: UsageReport; now: number }) {
  if (isNothingUsed(report)) {
    return (
      <ListGroup label="This month">
        <StateLine kind="note" text="Nothing used yet" />
      </ListGroup>
    );
  }
  const turns = report.turn_accounting;
  const total = totalSpend(report);
  const plans = planRows(report, now);
  const keys = keyRows(report);
  return (
    <>
      {total && <StatGroup stats={[{ value: formatMoney(total.amount, total.currency), label: "spent this month" }]} />}
      {turns && turns.turns > 0 && (
        <ListGroup label="Agent turns this month">
          <StatGroup stats={[
            { value: String(turns.turns), label: "turns" },
            { value: String(turns.slow), label: "over 2 minutes" },
            { value: String(turns.stalled), label: "stalled" },
            ...(turns.tools ? [{ value: formatShare(turns.tool_errors / turns.tools), label: "tool error rate" }] : []),
          ]} />
          {Object.entries(turns.costs_micros).map(([unit, amount]) => (
            <StateLine key={unit} kind="note" text={"Known turn cost " + formatMoney(amount / 1_000_000, unit)} />
          ))}
          {turns.unknown_costs > 0 && <StateLine kind="note" text={"Cost unavailable for " + turns.unknown_costs + (turns.unknown_costs === 1 ? " turn" : " turns")} />}
        </ListGroup>
      )}
      <MeteredGroup label="Plans" rows={plans.rows} unsourced={plans.unsourced} />
      <MeteredGroup label="Per use" rows={keys.rows} unsourced={keys.unsourced} />
      <MeteredGroup label="GitHub Actions" rows={actionRows(report)} unsourced={report.actions ? [] : [{ id: "actions", provider: "github", label: "Minutes and cost" }]} />
    </>
  );
}
