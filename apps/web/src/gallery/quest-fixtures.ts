import type { GateReceipt, ProjectRule, QuestChecks, QuestPlan } from "../settings-api";

export const QUEST_COMMIT = "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20";
const EARLIER_COMMIT = "9b1d3e7a2c4f6a8b0d2e4f6a8c0e2a4b6d8f0a2c";

export const QUEST_CHECKS: QuestChecks = {
  tier: "standard",
  stages: [
    {
      step_id: "plan",
      kind: "plan",
      depends_on: [],
      checks: [
        {
          id: "acceptance-written",
          name: "Acceptance written",
          result: "passed",
          summary: "4 checks",
          ran_by: { kind: "engine" },
          commit: EARLIER_COMMIT,
          evidence: { receipt_id: "receipt-acceptance", findings: [] },
        },
      ],
    },
    {
      step_id: "build",
      kind: "implement",
      depends_on: ["plan"],
      checks: [
        {
          id: "type-check",
          name: "Type check",
          result: "passed",
          ran_by: { kind: "engine" },
          commit: QUEST_COMMIT,
          evidence: { receipt_id: "receipt-types", command: ["npx", "tsc", "--noEmit"], findings: [] },
        },
        {
          id: "unit-tests",
          name: "Unit tests",
          result: "passed",
          summary: "212 passed",
          ran_by: { kind: "engine" },
          commit: QUEST_COMMIT,
          evidence: { receipt_id: "receipt-units", command: ["npm", "test"], output: "tests 212\npass 212\nfail 0", findings: [] },
        },
        {
          id: "rules",
          name: "Rules",
          result: "passed",
          summary: "6 hold",
          ran_by: { kind: "engine" },
          commit: QUEST_COMMIT,
          evidence: { receipt_id: "receipt-rules", findings: [] },
        },
      ],
    },
    {
      step_id: "review",
      kind: "review",
      depends_on: ["build"],
      checks: [
        {
          id: "independent-review",
          name: "Review",
          result: "passed",
          summary: "approved",
          ran_by: { kind: "goblin", step_id: "review" },
          commit: QUEST_COMMIT,
          evidence: { receipt_id: "receipt-review", findings: [] },
        },
        { id: "security-review", name: "Security review", result: "not_run", ran_by: { kind: "goblin", step_id: "review" } },
      ],
    },
    {
      step_id: "test",
      kind: "verify",
      depends_on: ["build"],
      checks: [
        {
          id: "acceptance-tests",
          name: "Acceptance tests",
          result: "failed",
          summary: "1 of 4 failed",
          ran_by: { kind: "engine" },
          commit: QUEST_COMMIT,
          evidence: {
            receipt_id: "receipt-acceptance-tests",
            command: ["npm", "run", "test:browser"],
            output: "login keeps the session after 30 minutes\nexpected the dashboard, found the sign-in page",
            findings: ["The refresh timer starts after the token has expired"],
          },
        },
        { id: "product-test", name: "Product test", result: "not_run", ran_by: { kind: "goblin", step_id: "test" } },
      ],
    },
  ],
};

export const GATE_PASSED: GateReceipt = {
  id: "verify-1",
  status: "passed",
  command: ["cargo", "test"],
  head: QUEST_COMMIT,
  verified_fingerprint: "sha256:9c1e44b2d07a",
  environment_digest: "local-default-v1",
  error: null,
};

export const GATE_FAILED: GateReceipt = {
  id: "verify-2",
  status: "failed",
  command: ["cargo", "test", "checkout"],
  head: EARLIER_COMMIT,
  verified_fingerprint: null,
  environment_digest: "local-default-v1",
  error: "test checkout::retry_twice failed",
};

export const GATE_RUNNING: GateReceipt = {
  id: "verify-3",
  status: "running",
  command: ["cargo", "test"],
  head: null,
  verified_fingerprint: null,
  environment_digest: "local-default-v1",
  error: null,
};

export const QUEST_PLAN: QuestPlan = {
  id: "plan-checkout",
  runs: [
    {
      nodes: [
        { id: "charge", task_id: "checkout-charge", project_id: "atlas", title: "Retry failed charges", phase: "linked", reason: null },
        { id: "banner", task_id: "checkout-banner", project_id: "atlas", title: "Show the retry banner", phase: "pending", reason: "waiting for recorded Ready dependencies" },
        { id: "receipt", task_id: "checkout-receipt", project_id: "atlas", title: "Email the receipt", phase: "pending", reason: null },
        { id: "audit", task_id: "checkout-audit", project_id: "atlas", title: "Audit old charges", phase: "stopped", reason: "plan stopped or deadline reached" },
      ],
    },
  ],
};

export const RULES: readonly ProjectRule[] = [
  { id: "timers", name: "Timers", count: 9, previous_count: 11 },
  { id: "comments", name: "Comments", count: 1204, previous_count: 2160 },
  { id: "new-documents", name: "New documents", count: 0, previous_count: 0 },
  { id: "engine-sleeps", name: "Engine sleeps", count: 12, previous_count: 11 },
];
