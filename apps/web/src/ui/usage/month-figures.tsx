import type { UsageReport } from "../../settings-api";
import { formatMoney } from "../figure-format";
import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import { StatGroup } from "../stream/stat-group";
import { actionRows, keyRows, planRows, totalSpend } from "../usage-figures";
import { MeteredGroup } from "./metered-group";

/** This month's spend and use: each plan against its limit, each per-use key in money, and GitHub Actions by repository. */
export function MonthFigures({ report, now }: { report: UsageReport; now: number }) {
  if (report.plans.length === 0 && report.keys.length === 0 && !report.actions) {
    return (
      <ListGroup label="This month">
        <StateLine kind="note" text="Nothing used yet" />
      </ListGroup>
    );
  }
  const total = totalSpend(report);
  const plans = planRows(report, now);
  const keys = keyRows(report);
  return (
    <>
      {total && <StatGroup stats={[{ value: formatMoney(total.amount, total.currency), label: "spent this month" }]} />}
      <MeteredGroup label="Plans" rows={plans.rows} unsourced={plans.unsourced} />
      <MeteredGroup label="Per use" rows={keys.rows} unsourced={keys.unsourced} />
      <MeteredGroup label="GitHub Actions" rows={actionRows(report)} unsourced={report.actions ? [] : [{ id: "actions", provider: "github", label: "Minutes and cost" }]} />
    </>
  );
}
