export type PagerKey = Pick<KeyboardEvent, "key" | "altKey" | "ctrlKey" | "metaKey">;

const NUMBER_KEY = /^[1-9]$/;

export function pagerText(index: number, total: number): string {
  return `${index + 1} of ${total}`;
}

export function pagerTarget(index: number, total: number, step: -1 | 1): number {
  return Math.min(Math.max(index + step, 0), total - 1);
}

export function pagerKeyTarget({ key, altKey, ctrlKey, metaKey }: PagerKey, index: number, total: number): number | null {
  if (altKey || ctrlKey || metaKey) return null;
  if (key === "ArrowLeft") return pagerTarget(index, total, -1);
  if (key === "ArrowRight") return pagerTarget(index, total, 1);
  return NUMBER_KEY.test(key) && Number(key) <= total ? Number(key) - 1 : null;
}
