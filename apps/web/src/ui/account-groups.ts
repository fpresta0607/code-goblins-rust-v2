import type { Account } from "../settings-api";
import { formatReset } from "./figure-format.ts";
import { allowanceText, isOverCap, isSpent, spendText } from "./usage-figures.ts";

export type AccountGroup = { provider: string; providerName: string; accounts: Account[] };

/** Accounts under their provider, providers by name, each provider's accounts in the order reported. */
export function groupAccounts(accounts: readonly Account[]): AccountGroup[] {
  const groups = new Map<string, AccountGroup>();
  for (const account of accounts) {
    const group = groups.get(account.provider);
    if (group) group.accounts.push(account);
    else groups.set(account.provider, { provider: account.provider, providerName: account.provider_name, accounts: [account] });
  }
  return [...groups.values()].sort((left, right) => left.providerName.localeCompare(right.providerName));
}

export function accountName(account: Account): string {
  return account.identity ?? "Unnamed account";
}

export function isAtLimit(account: Account): boolean {
  if (!account.usage) return false;
  return account.usage.kind === "allowance" ? isSpent(account.usage) : isOverCap(account.usage);
}

function billingText(account: Account): string {
  if (account.billing === "per_use") return "per use";
  return account.plan_name ? `${account.plan_name} plan` : "plan";
}

function usageText(account: Account, now: number, timeZone?: string): string | null {
  const usage = account.usage;
  if (!usage) return null;
  if (usage.kind === "spend") return spendText(usage);
  if (isSpent(usage)) return usage.resets_at_ms === undefined ? "limit reached" : `limit reached ${allowanceText(usage, now, timeZone)}`;
  const used = allowanceText(usage, now, timeZone);
  return usage.resets_at_ms === undefined ? used : `${used}, resets ${formatReset(usage.resets_at_ms, now, timeZone)}`;
}

/** The one secondary line of an account row: how it is charged, then its use against its limit. */
export function accountDetail(account: Account, now: number, timeZone?: string): string {
  if (account.state === "signed_out") return `${billingText(account)}, signed out`;
  const usage = usageText(account, now, timeZone);
  return usage ? `${billingText(account)}, ${usage}` : billingText(account);
}
