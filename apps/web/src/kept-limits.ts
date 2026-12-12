export const MAX_KEPT_VALUE_BYTES = 512 * 1024;

const encoder = new TextEncoder();

export function isWithinKeptBytes(value: string): boolean {
  return encoder.encode(value).length <= MAX_KEPT_VALUE_BYTES;
}
