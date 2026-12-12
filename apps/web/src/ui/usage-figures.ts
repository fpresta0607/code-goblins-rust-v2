import type { UsageReport } from "../settings-api";
import { clampRatio, formatMoney, formatReset, formatShare } from "./figure-format.ts";

export type Allowance = { used_ratio: number; window?: string; resets_at_ms?: number };
export type Spend = { spent: number; currency: string; cap?: number };

/** One reported figure: a label, its meter and the words beside it. */
export type UsageRow = { id: string; provider: string; label: string; value: string; ratio: number; isFull: boolean };
/** A plan, key or host that documents no way to read its figure. */
export type UnsourcedRow = { id: string; provider: string; label: string };

export function isSpent(allowance: Allowance): boolean {
  return allowance.used_ratio >= 1;
}

function limitText(resetsAtMs: number | undefined, now: number, timeZone?: string): string {
  return resetsAtMs === undefined ? "limit reached" : `until ${formatReset(resetsAtMs, now, timeZone)}`;
}

export function allowanceText(allowance: Allowance, now: number, timeZone?: string): string {
  if (isSpent(allowance)) return limitText(allowance.resets_at_ms, now, timeZone);
  const share = formatShare(allowance.used_ratio);
  return allowance.window ? `${share} of ${allowance.window}` : share;
}

export function spendText(spend: Spend): string {
  const spent = formatMoney(spend.spent, spend.currency);
  return spend.cap === undefined ? spent : `${spent} of ${formatMoney(spend.cap, spend.currency)}`;
}

export function isOverCap(spend: Spend): boolean {
  return spend.cap !== undefined && spend.spent >= spend.cap;
}

export function planRows(report: UsageReport, now: number, timeZone?: string): { rows: UsageRow[]; unsourced: UnsourcedRow[] } {
  const rows: UsageRow[] = [];
  const unsourced: UnsourcedRow[] = [];
  for (const plan of report.plans) {
    const label = plan.identity ?? plan.provider;
    if (plan.limit !== undefined) {
      rows.push({ id: plan.account_id, provider: plan.provider, label, value: limitText(plan.resets_at_ms, now, timeZone), ratio: 1, isFull: true });
      continue;
    }
    if (plan.used_ratio === undefined) {
      unsourced.push({ id: plan.account_id, provider: plan.provider, label });
      continue;
    }
    const allowance = { used_ratio: plan.used_ratio, window: plan.window, resets_at_ms: plan.resets_at_ms };
    rows.push({
      id: plan.account_id,
      provider: plan.provider,
      label,
      value: allowanceText(allowance, now, timeZone),
      ratio: clampRatio(plan.used_ratio),
      isFull: isSpent(allowance),
    });
  }
  return { rows, unsourced };
}

export function keyRows(report: UsageReport): { rows: UsageRow[]; unsourced: UnsourcedRow[] } {
  const rows: UsageRow[] = [];
  const unsourced: UnsourcedRow[] = [];
  report.keys.forEach((key, index) => {
    const id = `${key.provider}-${index}`;
    const label = key.name ?? key.provider;
    if (key.spent === undefined || key.currency === undefined) {
      unsourced.push({ id, provider: key.provider, label });
      return;
    }
    const spend = { spent: key.spent, currency: key.currency, cap: key.cap };
    // Without a cap there is nothing to measure against, so the meter stays empty.
    rows.push({ id, provider: key.provider, label, value: spendText(spend), ratio: key.cap === undefined ? 0 : clampRatio(key.spent / key.cap), isFull: isOverCap(spend) });
  });
  return { rows, unsourced };
}

/** Each repository against the plan's included minutes, or against the month's total where the host reports none. */
export function actionRows(report: UsageReport): UsageRow[] {
  const actions = report.actions;
  if (!actions) return [];
  const total = actions.repositories.reduce((sum, repository) => sum + repository.minutes, 0);
  const whole = actions.included_minutes ?? total;
  return actions.repositories.map((repository) => {
    const minutes = `${Math.round(repository.minutes)} min`;
    return {
      id: repository.repository,
      provider: "github",
      label: repository.repository,
      value: repository.cost !== undefined && actions.currency !== undefined ? `${minutes}, ${formatMoney(repository.cost, actions.currency)}` : minutes,
      ratio: whole > 0 ? clampRatio(repository.minutes / whole) : 0,
      isFull: false,
    };
  });
}

/** Money reported this month, added up. Null when nothing is reported or the currencies differ. */
export function totalSpend(report: UsageReport): { amount: number; currency: string } | null {
  const amounts: { amount: number; currency: string }[] = [];
  for (const key of report.keys) {
    if (key.spent !== undefined && key.currency !== undefined) amounts.push({ amount: key.spent, currency: key.currency });
  }
  const actionsCurrency = report.actions?.currency;
  for (const repository of report.actions?.repositories ?? []) {
    if (repository.cost !== undefined && actionsCurrency !== undefined) amounts.push({ amount: repository.cost, currency: actionsCurrency });
  }
  if (amounts.length === 0 || amounts.some((entry) => entry.currency !== amounts[0].currency)) return null;
  // Summed in hundredths, so 3.3 and 2.7 make 6 and not 6.000000000000001.
  const hundredths = amounts.reduce((sum, entry) => sum + Math.round(entry.amount * 100), 0);
  return { amount: hundredths / 100, currency: amounts[0].currency };
}

export function isNothingUsed(report: UsageReport): boolean {
  return report.plans.length === 0 && report.keys.length === 0 && !report.actions && !report.turn_accounting?.turns;
}
