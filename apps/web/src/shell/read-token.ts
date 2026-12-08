/** Reads a design token for code that needs its value, such as a panel's minimum size. */
export function readToken(name: `--${string}`): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}
