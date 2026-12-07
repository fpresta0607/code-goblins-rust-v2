import assert from "node:assert/strict";
import test from "node:test";
import { resourceFreshness } from "./resource-freshness.ts";

test("resource readings distinguish recent, stale, disconnected and invalid timestamps", () => {
  assert.deepEqual(resourceFreshness(1000, 2000, true), { state: "recent", ageSeconds: 1 });
  assert.deepEqual(resourceFreshness(1000, 11001, true), { state: "stale", ageSeconds: 10 });
  assert.deepEqual(resourceFreshness(1000, 2000, false), { state: "disconnected", ageSeconds: 1 });
  assert.deepEqual(resourceFreshness(3000, 2000, true), { state: "unknown", ageSeconds: null });
  assert.deepEqual(resourceFreshness(NaN, 2000, true), { state: "unknown", ageSeconds: null });
  assert.deepEqual(resourceFreshness(0, 2000, false), { state: "disconnected", ageSeconds: null });
});
