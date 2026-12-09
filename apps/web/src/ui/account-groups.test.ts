import test from "node:test";
import assert from "node:assert/strict";
import { ACCOUNTS } from "../gallery/settings-fixtures.ts";
import type { Account } from "../settings-api.ts";
import { accountDetail, accountName, groupAccounts, isAtLimit } from "./account-groups.ts";

const NOW = Date.UTC(2026, 11, 8, 12);
const byId = (id: string): Account => {
  const account = ACCOUNTS.find((candidate) => candidate.id === id);
  assert.ok(account, id);
  return account;
};

test("groupAccounts puts every account under its provider, providers by name", () => {
  const groups = groupAccounts(ACCOUNTS);
  assert.deepEqual(
    groups.map((group) => [group.providerName, group.accounts.map((account) => account.id)]),
    [
      ["Anthropic", ["anthropic-dana", "anthropic-team"]],
      ["Google", ["google-dana"]],
      ["OpenAI", ["openai-dana"]],
      ["OpenRouter", ["openrouter-main"]],
    ],
  );
});

test("groupAccounts keeps two accounts with one email apart when their providers differ", () => {
  const dana = groupAccounts(ACCOUNTS).filter((group) => group.accounts.some((account) => account.identity === "dana@atlas.example"));
  assert.deepEqual(dana.map((group) => group.provider), ["anthropic", "google", "openai"]);
});

test("groupAccounts returns no groups for no accounts", () => {
  assert.deepEqual(groupAccounts([]), []);
});

test("accountName falls back when a provider reports no identity", () => {
  assert.equal(accountName(byId("anthropic-dana")), "dana@atlas.example");
  assert.equal(accountName({ ...byId("anthropic-dana"), identity: undefined }), "Unnamed account");
});

const DETAILS: readonly [string, string][] = [
  ["anthropic-dana", "Max plan, 62% of week, resets Thursday"],
  ["anthropic-team", "Max plan, limit reached until Thursday"],
  ["openai-dana", "Plus plan, 38% of week, resets Dec 18"],
  ["openrouter-main", "per use, $18.40 of $50"],
  ["google-dana", "per use, signed out"],
];
for (const [id, detail] of DETAILS) {
  test(`accountDetail reads "${detail}" for ${id}`, () => assert.equal(accountDetail(byId(id), NOW, "UTC"), detail));
}

test("accountDetail says only how an account is charged when its use is not reported", () => {
  assert.equal(accountDetail({ ...byId("anthropic-dana"), usage: undefined, plan_name: undefined }, NOW, "UTC"), "plan");
});

test("isAtLimit is true for a spent plan and for spend at its cap", () => {
  assert.equal(isAtLimit(byId("anthropic-team")), true);
  assert.equal(isAtLimit(byId("anthropic-dana")), false);
  assert.equal(isAtLimit(byId("google-dana")), false);
  assert.equal(isAtLimit({ ...byId("openrouter-main"), usage: { kind: "spend", currency: "USD", spent: 50, cap: 50 } }), true);
});
