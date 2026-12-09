const MINUTE_MS = 60_000;
const DAY_MS = 86_400_000;
const SIZE_UNITS = ["KB", "MB", "GB", "TB"] as const;
const GIGABYTE_UNIT = 2;

export function formatMoney(amount: number, currency: string): string {
  return new Intl.NumberFormat("en-US", {
    style: "currency",
    currency,
    minimumFractionDigits: Number.isInteger(amount) ? 0 : 2,
    maximumFractionDigits: 2,
  }).format(amount);
}

export function clampRatio(ratio: number): number {
  return Math.min(Math.max(ratio, 0), 1);
}

export function formatShare(ratio: number): string {
  return `${Math.round(clampRatio(ratio) * 100)}%`;
}

export function formatTokens(tokens: number): string {
  if (tokens >= 999_500) return `${Number((tokens / 1_000_000).toFixed(1))}M`;
  if (tokens >= 1_000) return `${Math.round(tokens / 1_000)}K`;
  return String(tokens);
}

/** Decimal units, as a disk is sold: 1 GB is 1,000,000,000 bytes. */
export function formatSize(bytes: number): string {
  if (bytes < 1_000) return `${bytes} B`;
  let value = bytes / 1_000;
  let unit = 0;
  while (Math.round(value) >= 1_000 && unit < SIZE_UNITS.length - 1) {
    value /= 1_000;
    unit += 1;
  }
  const shown = unit >= GIGABYTE_UNIT && value < 10 ? Number(value.toFixed(1)) : Math.round(value);
  return `${shown} ${SIZE_UNITS[unit]}`;
}

export function formatDay(at: number, timeZone?: string): string {
  return new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", timeZone }).format(at);
}

export function formatFinished(at: number, locales?: Intl.LocalesArgument, timeZone?: string): string {
  return new Intl.DateTimeFormat(locales, { year: "numeric", month: "short", day: "numeric", hour: "numeric", minute: "2-digit", timeZone }).format(at);
}

/** When a limit resets: the time today, the weekday this week, the date after that. */
export function formatReset(at: number, now: number, timeZone?: string): string {
  const ahead = at - now;
  if (ahead < DAY_MS) return new Intl.DateTimeFormat("en-US", { hour: "numeric", minute: "2-digit", timeZone }).format(at);
  if (ahead < 7 * DAY_MS) return new Intl.DateTimeFormat("en-US", { weekday: "long", timeZone }).format(at);
  return formatDay(at, timeZone);
}

export function formatAgo(at: number, now: number): string {
  const minutes = Math.floor((now - at) / MINUTE_MS);
  if (minutes < 1) return "just now";
  const relative = new Intl.RelativeTimeFormat("en-US", { numeric: "always" });
  if (minutes < 60) return relative.format(-minutes, "minute");
  if (minutes < 24 * 60) return relative.format(-Math.floor(minutes / 60), "hour");
  return relative.format(-Math.floor(minutes / (24 * 60)), "day");
}

/** The calendar month a moment falls in, as YYYY-MM. */
export function monthOf(at: number, timeZone?: string): string {
  return new Intl.DateTimeFormat("en-CA", { year: "numeric", month: "2-digit", timeZone }).format(at);
}

/** "2026-12" reads "December". */
export function monthName(month: string): string {
  const [year, monthNumber] = month.split("-").map(Number);
  return new Intl.DateTimeFormat("en-US", { month: "long", timeZone: "UTC" }).format(Date.UTC(year, monthNumber - 1, 1));
}

export function joinWords(words: readonly string[]): string {
  return new Intl.ListFormat("en-US", { style: "long", type: "conjunction" }).format(words);
}
