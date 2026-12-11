export const MAX_KEPT_VALUE_BYTES = 512 * 1024;

const encoder = new TextEncoder();

export function newestWithinKeptBytes<T>(entries: readonly T[], count: number): string {
  let kept = entries.slice(-count);
  let serialized = JSON.stringify(kept);
  while (kept.length > 1 && encoder.encode(serialized).length > MAX_KEPT_VALUE_BYTES) {
    kept = kept.slice(1);
    serialized = JSON.stringify(kept);
  }
  return serialized;
}
