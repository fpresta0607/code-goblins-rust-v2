import test from "node:test";
import assert from "node:assert/strict";
import { STORAGE } from "../gallery/settings-fixtures.ts";
import { STORAGE_LIMIT_STEPS, nextStorageLimit, regenerableBytes, storageBars } from "./storage-rules.ts";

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
      ["Temporary files", "40 MB"],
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
  assert.deepEqual(storageBars(empty).map((bar) => bar.ratio), [0, 0, 0, 0, 0, 0, 0]);
});

test("regenerableBytes counts only what can be rebuilt, never worktrees", () => {
  assert.equal(regenerableBytes(STORAGE), 10_740_000_000);
  assert.equal(regenerableBytes({ ...STORAGE, kinds: STORAGE.kinds.filter((entry) => entry.kind === "worktrees") }), 0);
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
