import { FactList } from "../cards/fact-list";
import { HarnessMark } from "../harness-mark";
import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import { BarList } from "../stream/bar-list";
import type { UnsourcedRow, UsageRow } from "../usage-figures";

type MeteredGroupProps = {
  label: string;
  rows: readonly UsageRow[];
  unsourced: readonly UnsourcedRow[];
  failure?: string;
};

/** Reported figures as meters, then one line for each figure that has no documented source. No estimate stands in for one. */
export function MeteredGroup({ label, rows, unsourced, failure }: MeteredGroupProps) {
  if (rows.length === 0 && unsourced.length === 0 && !failure) return null;
  return (
    <ListGroup label={label}>
      {rows.length > 0 && (
        <BarList
          isWide
          label={`${label}: ${rows.map((row) => `${row.label} ${row.value}`).join(", ")}`}
          bars={rows.map((row) => ({ label: row.label, value: row.value, ratio: row.ratio, isFull: row.isFull, lead: <HarnessMark harness={row.provider} /> }))}
        />
      )}
      {unsourced.length > 0 && <FactList facts={unsourced.map((row) => ({ harness: row.provider, text: `${row.label}: no documented source` }))} />}
      {failure && <StateLine kind="error" text={failure} />}
    </ListGroup>
  );
}
