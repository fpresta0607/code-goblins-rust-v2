import test from "node:test";
import assert from "node:assert/strict";
import { USAGE, USAGE_EMPTY, USAGE_UNSOURCED } from "../gallery/settings-fixtures.ts";
import { usageReportSchema } from "../settings-api.ts";
import { actionRows, allowanceText, isNothingUsed, keyRows, planRows, spendText, totalSpend } from "./usage-figures.ts";

const NOW = Date.UTC(2026, 11, 8, 12);
const THURSDAY = Date.UTC(2026, 11, 10, 12);

test("allowanceText reads the share of its window below the limit", () => {
  assert.equal(allowanceText({ used_ratio: 0.62, window: "week", resets_at_ms: THURSDAY }, NOW, "UTC"), "62% of week");
  assert.equal(allowanceText({ used_ratio: 0.4 }, NOW, "UTC"), "40%");
});

test("allowanceText reads when a spent plan comes back", () => {
  assert.equal(allowanceText({ used_ratio: 1, window: "week", resets_at_ms: THURSDAY }, NOW, "UTC"), "until Thursday");
  assert.equal(allowanceText({ used_ratio: 1.2, window: "week" }, NOW, "UTC"), "limit reached");
});

test("spendText reads money against its cap, or alone without one", () => {
  assert.equal(spendText({ spent: 18.4, cap: 50, currency: "USD" }), "$18.40 of $50");
  assert.equal(spendText({ spent: 18.4, currency: "USD" }), "$18.40");
});

test("planRows meters each reported plan and marks a spent one full", () => {
  const { rows, unsourced } = planRows(USAGE, NOW, "UTC");
  assert.deepEqual(
    rows.map((row) => [row.label, row.value, row.ratio, row.isFull]),
    [
      ["dana", "62% of week", 0.62, false],
      ["team", "until Thursday", 1, true],
      ["dana", "until Dec 18", 1, true],
    ],
  );
  assert.deepEqual(unsourced, []);
});

test("a plan the engine reports at its limit, with no share, reads its reset where the share was", () => {
  const limit = { message: "Usage limit reached", reached_at_ms: NOW };
  const reply = usageReportSchema.parse({
    month: "2026-12",
    plans: [
      { account_id: "claude.default", provider: "anthropic", limit, resets_at_ms: THURSDAY },
      { account_id: "claude.work", provider: "anthropic", limit },
      { account_id: "codex.default", provider: "openai" },
    ],
    keys: [{ provider: "openrouter" }],
  });

  const { rows, unsourced } = planRows(reply, NOW, "UTC");

  assert.deepEqual(
    rows.map((row) => [row.id, row.value, row.ratio, row.isFull]),
    [
      ["claude.default", "until Thursday", 1, true],
      ["claude.work", "limit reached", 1, true],
    ],
  );
  assert.deepEqual(unsourced.map((row) => row.id), ["codex.default"]);
});

test("a plan or key with no reported figure is listed as unsourced and never metered", () => {
  const plans = planRows(USAGE_UNSOURCED, NOW, "UTC");
  assert.deepEqual(plans.rows.map((row) => row.id), ["anthropic-dana"]);
  assert.deepEqual(plans.unsourced, [{ id: "google-dana", provider: "google", label: "dana" }]);
  const keys = keyRows(USAGE_UNSOURCED);
  assert.deepEqual(keys.rows, []);
  assert.deepEqual(keys.unsourced.map((row) => row.label), ["voices-main"]);
});

test("keyRows meters spend against its cap and leaves the meter empty without one", () => {
  assert.deepEqual(keyRows(USAGE).rows, [{ id: "openrouter-0", provider: "openrouter", label: "goblins-main", value: "$18.40 of $50", ratio: 0.368, isFull: false }]);
  const [uncapped] = keyRows({ ...USAGE_EMPTY, keys: [{ provider: "openrouter", currency: "USD", spent: 4 }] }).rows;
  assert.deepEqual([uncapped.label, uncapped.value, uncapped.ratio], ["openrouter", "$4", 0]);
  const [over] = keyRows({ ...USAGE_EMPTY, keys: [{ provider: "openrouter", currency: "USD", spent: 60, cap: 50 }] }).rows;
  assert.deepEqual([over.ratio, over.isFull], [1, true]);
});

test("actionRows reads minutes and cost by repository as a share of the month", () => {
  assert.deepEqual(
    actionRows(USAGE).map((row) => [row.label, row.value, Math.round(row.ratio * 100)]),
    [
      ["atlas", "412 min, $3.30", 55],
      ["shop-api", "338 min, $2.70", 45],
    ],
  );
});

test("actionRows measures against included minutes when the host reports them, and omits a cost it does not report", () => {
  const rows = actionRows({ ...USAGE_EMPTY, actions: { included_minutes: 2000, repositories: [{ repository: "atlas", minutes: 500 }] } });
  assert.deepEqual(rows.map((row) => [row.value, row.ratio]), [["500 min", 0.25]]);
  assert.deepEqual(actionRows(USAGE_EMPTY), []);
});

test("totalSpend adds what keys and Actions report in one currency", () => {
  assert.deepEqual(totalSpend(USAGE), { amount: 24.4, currency: "USD" });
});

test("totalSpend is null with nothing reported or with mixed currencies", () => {
  assert.equal(totalSpend(USAGE_EMPTY), null);
  assert.equal(totalSpend(USAGE_UNSOURCED), null);
  const mixed = { ...USAGE_EMPTY, keys: [{ provider: "a", currency: "USD", spent: 1 }, { provider: "b", currency: "EUR", spent: 1 }] };
  assert.equal(totalSpend(mixed), null);
});

test("a failed read of the host's usage is something to show, not nothing used", () => {
  assert.equal(isNothingUsed(USAGE_EMPTY), true);
  assert.equal(isNothingUsed({ ...USAGE_EMPTY, actions_failure: "GitHub Actions usage could not be read: gh is not signed in" }), false);
});
