export function pagerText(index: number, total: number): string {
  return `${index + 1} of ${total}`;
}

export function pagerTarget(index: number, total: number, step: -1 | 1): number {
  return Math.min(Math.max(index + step, 0), total - 1);
}
