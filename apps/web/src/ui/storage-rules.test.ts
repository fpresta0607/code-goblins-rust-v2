import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { STORAGE, STORAGE_FILLING } from "../gallery/settings-fixtures.ts";
import { storageReportSchema } from "../settings-api.ts";
import { DEFAULT_STORAGE_LIMIT_BYTES, STORAGE_LIMIT_STEPS, diskWarning, nextStorageLimit, regenerableBytes, storageBars } from "./storage-rules.ts";

const GIGABYTE = 1_000_000_000;

test("storageBars names each kind with its size", () => {
  assert.deepEqual(
    storageBars(STORAGE).map((bar) => [bar.label, bar.value]),
    [
      ["Worktrees", "8.1 GB"],
      ["Build caches", "6.4 GB"],
      ["Package stores", "3.9 GB"],
      ["Agents", "1.2 GB"],
      ["Logs", "310 MB"],
      ["History", "2.2 GB"],
    ],
  );
});

test("storageBars sizes each bar as its share of everything held", () => {
  const bars = storageBars(STORAGE);
  assert.ok(Math.abs(bars.reduce((sum, bar) => sum + bar.ratio, 0) - 1) < 1e-9);
  assert.ok(bars[0].ratio > bars[1].ratio);
});

test("storageBars draws empty bars when nothing is held", () => {
  const empty = { ...STORAGE, kinds: STORAGE.kinds.map((entry) => ({ ...entry, bytes: 0 })) };
  assert.deepEqual(storageBars(empty).map((bar) => bar.ratio), [0, 0, 0, 0, 0, 0]);
});

test("regenerableBytes counts only what can be rebuilt, never worktrees", () => {
  assert.equal(regenerableBytes(STORAGE), 10_610_000_000);
  assert.equal(regenerableBytes({ ...STORAGE, kinds: STORAGE.kinds.filter((entry) => !entry.is_regenerable) }), 0);
});

test("regenerableBytes takes what the engine can clear now when it reports it", () => {
  assert.equal(regenerableBytes(STORAGE_FILLING), 9_600_000_000);
});

test("diskWarning names a filling or a full disk and nothing otherwise", () => {
  assert.deepEqual(diskWarning(STORAGE_FILLING), { label: "Disk filling", isFull: false });
  assert.deepEqual(diskWarning({ ...STORAGE_FILLING, disk: { free_bytes: 0, floor_bytes: 1, level: "hold" } }), { label: "Disk full", isFull: true });
  assert.equal(diskWarning({ ...STORAGE_FILLING, disk: { free_bytes: null, floor_bytes: 1, level: "unknown" } }), null);
  assert.equal(diskWarning(STORAGE), null);
});

test("an engine reply parses and keeps only what the screen reads", () => {
  const reply = { ...STORAGE_FILLING, other_bytes: 90, projects: [{ project_id: "atlas", bytes: 1 }], trend: [{ day_ms: 0, bytes: 1 }] };
  const parsed = storageReportSchema.parse(reply);
  assert.deepEqual(parsed, STORAGE_FILLING);
  assert.equal("other_bytes" in parsed, false);
});

const STEPS: readonly { from: number; direction: "up" | "down"; to: number | null }[] = [
  { from: 20, direction: "up", to: 50 },
  { from: 20, direction: "down", to: 10 },
  { from: 100, direction: "up", to: null },
  { from: 5, direction: "down", to: null },
  { from: 12, direction: "up", to: 20 },
  { from: 12, direction: "down", to: 10 },
];
for (const { from, direction, to } of STEPS) {
  test(`the limit steps ${direction} from ${from} GB to ${to === null ? "nothing" : `${to} GB`}`, () => {
    assert.equal(nextStorageLimit(from * GIGABYTE, direction), to === null ? null : to * GIGABYTE);
  });
}

test("the limit steps rise from 5 GB to 100 GB", () => {
  assert.deepEqual(STORAGE_LIMIT_STEPS.map((step) => step / GIGABYTE), [5, 10, 20, 50, 100]);
});

test("the default limit is the one the engine ships with", () => {
  const policy: unknown = JSON.parse(readFileSync(new URL("../../../../crates/goblins-core/policy/retention.json", import.meta.url), "utf8"));
  assert.ok(typeof policy === "object" && policy !== null && "regenerable_limit_bytes" in policy);
  assert.equal(DEFAULT_STORAGE_LIMIT_BYTES, policy.regenerable_limit_bytes);
  assert.ok(STORAGE_LIMIT_STEPS.includes(DEFAULT_STORAGE_LIMIT_BYTES));
});
