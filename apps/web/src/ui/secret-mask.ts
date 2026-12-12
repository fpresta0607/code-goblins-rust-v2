import type { ProviderKey } from "../settings-api";
import { formatDay, joinWords } from "./figure-format.ts";

/** The same for every secret, so its length says nothing about the value. */
export const SECRET_MASK = "********";

export function spendingLimit(provider: string): string {
  return `Only a spending limit on this key at ${provider} caps what you pay.`;
}

/** The one secondary line of a key row: the key's name, the fixed mask and when it last changed, then what it is used for. Never any part of the key. */
export function keyDetail(key: ProviderKey, timeZone?: string): string {
  const parts = [key.is_set ? `${key.name ?? "key"} ${SECRET_MASK}` : "no key"];
  if (key.is_set && key.updated_at_ms !== undefined) parts.push(`changed ${formatDay(key.updated_at_ms, timeZone)}`);
  if (key.used_for.length > 0) parts.push(joinWords(key.used_for));
  return parts.join(", ");
}
