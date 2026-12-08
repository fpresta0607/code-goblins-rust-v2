import type { ProviderKey } from "../settings-api";
import { joinWords } from "./figure-format.ts";

const SUFFIX_LENGTH = 4;

/** The same for every secret, so its length says nothing about the value. */
export const SECRET_MASK = "********";

/** A key's mask: the fixed mask, then at most the last four characters reported. Never the whole key. */
export function maskKey(suffix: string | undefined): string {
  return `${SECRET_MASK}${(suffix ?? "").slice(-SUFFIX_LENGTH)}`;
}

/** The one secondary line of a key row: the key's name and mask, then what it is used for. */
export function keyDetail(key: ProviderKey): string {
  const parts = [key.is_set ? `${key.name ?? "key"} ${maskKey(key.suffix)}` : "no key"];
  if (key.used_for.length > 0) parts.push(joinWords(key.used_for));
  return parts.join(", ");
}
