import type { StorageReport } from "../settings-api";
import { formatSize } from "./figure-format.ts";

type StorageKind = StorageReport["kinds"][number]["kind"];

const GIGABYTE = 1_000_000_000;

const KIND_LABELS: Readonly<Record<StorageKind, string>> = {
  worktrees: "Worktrees",
  build_caches: "Build caches",
  package_stores: "Package stores",
  agents: "Agents",
  logs: "Logs",
  history: "History",
};

/** The limit Goblins ships with, from the engine's retention policy. */
export const DEFAULT_STORAGE_LIMIT_BYTES = 20 * GIGABYTE;

/** The limits the owner steps through for data that can be rebuilt. */
export const STORAGE_LIMIT_STEPS: readonly number[] = [5, 10, 20, 50, 100].map((gigabytes) => gigabytes * GIGABYTE);

export type StorageBar = { kind: StorageKind; label: string; value: string; ratio: number };

/** Each kind as its share of everything Goblins holds. */
export function storageBars(report: StorageReport): StorageBar[] {
  const total = report.kinds.reduce((sum, entry) => sum + entry.bytes, 0);
  return report.kinds.map((entry) => ({ kind: entry.kind, label: KIND_LABELS[entry.kind], value: formatSize(entry.bytes), ratio: total > 0 ? entry.bytes / total : 0 }));
}

/** What clearing would free. Work that has not landed is never part of it. */
export function regenerableBytes(report: StorageReport): number {
  return report.reclaimable_bytes ?? report.kinds.filter((entry) => entry.is_regenerable).reduce((sum, entry) => sum + entry.bytes, 0);
}

const DISK_LABELS = { warn: "Disk filling", hold: "Disk full" } as const;

export function diskWarning(report: StorageReport): { label: string; isFull: boolean } | null {
  const level = report.disk?.level;
  if (level === "warn" || level === "hold") return { label: DISK_LABELS[level], isFull: level === "hold" };
  return null;
}

/** The next limit up or down, or null at either end. */
export function nextStorageLimit(current: number, direction: "up" | "down"): number | null {
  if (direction === "up") return STORAGE_LIMIT_STEPS.find((step) => step > current) ?? null;
  return STORAGE_LIMIT_STEPS.filter((step) => step < current).at(-1) ?? null;
}
