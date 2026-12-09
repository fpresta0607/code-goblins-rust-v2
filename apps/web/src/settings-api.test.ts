import assert from "node:assert/strict";
import test from "node:test";
import type { z } from "zod";
import { ApiError } from "./client.ts";
import * as questFixtures from "./gallery/quest-fixtures.ts";
import * as fixtures from "./gallery/settings-fixtures.ts";
import {
  accountSchema,
  agentModelsSchema,
  agentOverviewSchema,
  ceoChoiceSchema,
  connectorSchema,
  createSettingsClient,
  environmentSchema,
  gateReceiptSchema,
  goblinContextSchema,
  installedAgentSchema,
  playbookSchema,
  projectRuleSchema,
  projectSchema,
  providerKeySchema,
  questChecksSchema,
  questPlanSchema,
  registryAgentSchema,
  storageReportSchema,
  updatesReportSchema,
  usageReportSchema,
} from "./settings-api.ts";

type Call = { path: string; options: RequestInit };

async function withResponses<Result>(responses: readonly { status?: number; body: unknown }[], run: (calls: Call[]) => Promise<Result>): Promise<Result> {
  const calls: Call[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, options) => {
    const response = responses[calls.length] ?? responses[responses.length - 1];
    calls.push({ path: String(input), options: options ?? {} });
    return new Response(JSON.stringify(response.body), { status: response.status ?? 200 });
  };
  try {
    return await run(calls);
  } finally {
    globalThis.fetch = original;
  }
}

const each = <Item>(schema: z.ZodType<Item, z.ZodTypeDef, unknown>, items: readonly Item[]) => items.map((item) => [schema, item] as const);

const FIXTURE_CASES: readonly (readonly [z.ZodType<unknown, z.ZodTypeDef, unknown>, unknown])[] = [
  ...each(updatesReportSchema, [fixtures.UPDATES_NONE, fixtures.UPDATES_ONE, fixtures.UPDATES_TWO, fixtures.UPDATES_SEVERAL, fixtures.UPDATES_IN_FLIGHT]),
  ...each(installedAgentSchema, fixtures.AGENTS_EVERY_STATE),
  ...each(agentOverviewSchema, [fixtures.AGENT_OVERVIEW]),
  ...each(registryAgentSchema, fixtures.REGISTRY),
  ...each(accountSchema, fixtures.ACCOUNTS),
  ...each(agentModelsSchema, [fixtures.MODELS]),
  ...each(providerKeySchema, fixtures.KEYS),
  ...each(ceoChoiceSchema, fixtures.CEO_RUNNER_CHOICES),
  ...each(usageReportSchema, [fixtures.USAGE, fixtures.USAGE_EMPTY, fixtures.USAGE_UNSOURCED]),
  ...each(goblinContextSchema, fixtures.CONTEXTS),
  ...each(storageReportSchema, [fixtures.STORAGE]),
  ...each(environmentSchema, [fixtures.ENVIRONMENT_EMPTY, fixtures.ENVIRONMENT_SHARED, fixtures.ENVIRONMENT_ATLAS, fixtures.ENVIRONMENT_WAITING]),
  ...each(connectorSchema, fixtures.CONNECTORS),
  ...each(playbookSchema, fixtures.PLAYBOOKS),
  ...each(projectSchema, fixtures.PROJECTS),
  ...each(questChecksSchema, [questFixtures.QUEST_CHECKS]),
  ...each(gateReceiptSchema, [questFixtures.GATE_PASSED, questFixtures.GATE_FAILED, questFixtures.GATE_RUNNING]),
  ...each(projectRuleSchema, questFixtures.RULES),
  ...each(questPlanSchema, [questFixtures.QUEST_PLAN]),
];

test("every gallery fixture satisfies the contract unchanged", () => {
  for (const [schema, fixture] of FIXTURE_CASES) assert.deepEqual(schema.parse(fixture), fixture);
});

test("a key response never carries the key to the screen", async () => {
  const leaked = { provider: "openrouter", provider_name: "OpenRouter", is_set: true, suffix: "alue", used_for: [], secret: "example-value" };
  await withResponses([{ body: { keys: [leaked] } }], async () => {
    const keys = await createSettingsClient("token").keys();
    assert.ok(!JSON.stringify(keys).includes("example-value"));
    assert.equal(keys[0].suffix, "alue");
  });
});

test("a key suffix longer than four characters is refused", async () => {
  const whole = { provider: "openrouter", provider_name: "OpenRouter", is_set: true, suffix: "example-value", used_for: [] };
  await withResponses([{ body: { keys: [whole] } }], async () => {
    await assert.rejects(createSettingsClient("token").keys(), (error: unknown) => error instanceof Error && !error.message.includes("example-value"));
  });
});

test("a secret variable response is stripped of any value", async () => {
  const leaked = { name: "REGISTRY_TOKEN", is_secret: true, value: "example-value", updated_at_ms: 1, agent_ids: [] };
  await withResponses([{ body: { variables: [leaked], requests: [] } }], async () => {
    const environment = await createSettingsClient("token").environment({ kind: "all_projects" });
    assert.deepEqual(environment.variables, [{ name: "REGISTRY_TOKEN", is_secret: true, updated_at_ms: 1, agent_ids: [] }]);
  });
});

test("saving a key sends it in the body only", async () => {
  const saved = { provider: "openrouter", provider_name: "OpenRouter", is_set: true, suffix: "alue", used_for: [] };
  await withResponses([{ body: { key: saved } }], async (calls) => {
    await createSettingsClient("token").saveKey("openrouter", "example-value");
    assert.equal(calls[0].path, "/v2/keys/openrouter");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { secret: "example-value" });
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), "token");
  });
});

test("a variable is written under its scope and a secret value stays in the body", async () => {
  const stored = { name: "DATABASE_URL", is_secret: true, updated_at_ms: 1, agent_ids: ["codex"] };
  await withResponses([{ body: { variable: stored } }], async (calls) => {
    const client = createSettingsClient("token");
    const variable = await client.setVariable({ kind: "project", project_id: "shop api" }, "DATABASE_URL", { is_secret: true, value: "example-value", agent_ids: ["codex"] });
    assert.equal(calls[0].path, "/v2/projects/shop%20api/environment/DATABASE_URL");
    assert.ok(!calls[0].path.includes("example-value"));
    assert.deepEqual(variable, stored);
    await client.removeVariable({ kind: "all_projects" }, "LOG_LEVEL");
    assert.equal(calls[1].path, "/v2/environment/LOG_LEVEL/remove");
  });
});

test("an update is applied by kind and id with its operation", async () => {
  await withResponses([{ body: { update: { ...fixtures.AGENT_UPDATE, state: "applying" } } }], async (calls) => {
    const update = await createSettingsClient("token").applyUpdate(fixtures.AGENT_UPDATE, "operation-1");
    assert.equal(calls[0].path, "/v2/updates/agent/codex/apply");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { operation_id: "operation-1" });
    assert.equal(update.state, "applying");
  });
});

test("the agent overview reads the engine's shape and keeps only what the screens use", async () => {
  const failure = { category: "no_answer", message: "no reply to its probe", retry_at_ms: null, at_ms: 5 };
  const engine = {
    agents: [
      { id: "claude-acp", name: "Claude Code", description: "ACP adapter", icon_url: "https://cdn.example/claude.svg", state: "ready", version: "0.115.1", offered_version: "0.116.0", update_available: true, reason: null, sign_in: null, report: { protocol_version: 1 }, probed_at_ms: 4 },
      { id: "pi-acp", name: "Pi", state: "failed", version: "0.0.35", offered_version: null, update_available: false, reason: failure, sign_in: null, report: null, probed_at_ms: null },
    ],
    available: [{ id: "opencode", name: "OpenCode", version: "1.0.3", description: "", distributions: ["npx"], state: "not_installed", installable: true, unavailable_reason: null, reason: null }],
    registry: { source: "starter" },
  };
  await withResponses([{ body: engine }], async (calls) => {
    const overview = await createSettingsClient("token").agents();
    assert.equal(calls[0].path, "/v2/agents");
    assert.deepEqual(overview, {
      agents: [
        { id: "claude-acp", name: "Claude Code", state: "ready", version: "0.115.1", reason: null },
        { id: "pi-acp", name: "Pi", state: "failed", version: "0.0.35", reason: { message: "no reply to its probe" } },
      ],
      available: [{ id: "opencode", name: "OpenCode", version: "1.0.3", state: "not_installed", installable: true, unavailable_reason: null, reason: null }],
    });
  });
});

const ICON_CASES = [
  { name: "an update", path: "/v2/updates", read: (client: ReturnType<typeof createSettingsClient>) => client.updates().then((report) => report.updates), body: (icons: readonly string[]) => ({ ...fixtures.UPDATES_NONE, updates: icons.map((icon_url, index) => ({ ...fixtures.AGENT_UPDATE, id: `agent-${index}`, icon_url })) }) },
  { name: "a registry agent", path: "/v2/acp/registry", read: (client: ReturnType<typeof createSettingsClient>) => client.registryAgents(), body: (icons: readonly string[]) => ({ agents: icons.map((icon_url, index) => ({ ...fixtures.REGISTRY[0], id: `agent-${index}`, icon_url })) }) },
];

for (const { name, path, read, body } of ICON_CASES) {
  test(`${name} with an icon on another site keeps its row and loses only that icon`, async () => {
    await withResponses([{ body: body(["https://cdn.example/lantern.svg", "/v2/icons/quill.svg"]) }], async (calls) => {
      const rows = await read(createSettingsClient("token"));
      assert.equal(calls[0].path, path);
      assert.deepEqual(
        rows.map((row) => [row.id, row.icon_url]),
        [
          ["agent-0", undefined],
          ["agent-1", "/v2/icons/quill.svg"],
        ],
      );
    });
  });
}

test("installing an agent sends its operation once and reads nothing back", async () => {
  await withResponses([{ body: { agent: { id: "opencode", state: "installed" } } }], async (calls) => {
    assert.equal(await createSettingsClient("token").installAgent("opencode", "operation-1"), undefined);
    assert.equal(calls[0].path, "/v2/agents/opencode/install");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { operation_id: "operation-1" });
  });
});

test("a quest's checks, a gate receipt and a project's rules are read from their own paths", async () => {
  const engineGate = { ...questFixtures.GATE_PASSED, project_id: "task-1", session_id: "gate-session", input: { algorithm: "sha256", digest: "9c1e", paths: 3, bytes: 90 } };
  await withResponses([{ body: questFixtures.QUEST_CHECKS }, { body: { gate: engineGate } }, { body: { rules: questFixtures.RULES } }], async (calls) => {
    const client = createSettingsClient("token");
    assert.deepEqual(await client.questChecks("login fix"), questFixtures.QUEST_CHECKS);
    assert.deepEqual(await client.gateReceipt("task-1", "verify-1"), questFixtures.GATE_PASSED);
    assert.deepEqual(await client.projectRules("atlas"), questFixtures.RULES);
    assert.deepEqual(
      calls.map((call) => call.path),
      ["/v2/tasks/login%20fix/checks", "/v2/projects/task-1/gates/verify-1", "/v2/projects/atlas/rules"],
    );
  });
});

const stagesOf = (stages: unknown) => ({ ...questFixtures.QUEST_CHECKS, stages });
const [PLAN_STAGE, BUILD_STAGE] = questFixtures.QUEST_CHECKS.stages;
const PASSED_CHECK = BUILD_STAGE.checks[0];

const REFUSED_QUEST_CHECKS: readonly { name: string; report: unknown }[] = [
  { name: "a stage that waits for a stage listed after it", report: stagesOf([{ ...PLAN_STAGE, depends_on: ["build"] }, BUILD_STAGE]) },
  { name: "a stage that waits for a stage the quest does not have", report: stagesOf([PLAN_STAGE, { ...BUILD_STAGE, depends_on: ["design"] }]) },
  { name: "a stage listed twice", report: stagesOf([PLAN_STAGE, { ...PLAN_STAGE, depends_on: ["plan"] }]) },
  { name: "a passed check with no evidence", report: stagesOf([{ ...PLAN_STAGE, checks: [{ ...PASSED_CHECK, evidence: undefined }] }]) },
  { name: "a commit that is not a commit hash", report: stagesOf([{ ...PLAN_STAGE, checks: [{ ...PASSED_CHECK, commit: "main" }] }]) },
  { name: "a check result the screen does not know", report: stagesOf([{ ...PLAN_STAGE, checks: [{ ...PASSED_CHECK, result: "skipped" }] }]) },
  { name: "a checking tier the screen does not know", report: { ...questFixtures.QUEST_CHECKS, tier: "light" } },
  { name: "a stage of a kind the engine does not run", report: stagesOf([{ ...PLAN_STAGE, kind: "deploy" }]) },
  { name: "a stage that does not name its kind", report: stagesOf([{ ...PLAN_STAGE, kind: undefined }]) },
];

for (const { name, report } of REFUSED_QUEST_CHECKS) {
  test(`quest checks with ${name} are refused`, () => {
    assert.equal(questChecksSchema.safeParse(report).success, false);
  });
}

test("a check that has not run carries no commit and no evidence to the screen", () => {
  const notRun = { id: "product-test", name: "Product test", result: "not_run", ran_by: { kind: "engine" }, commit: questFixtures.QUEST_COMMIT, evidence: { receipt_id: "stale", findings: [] } };
  assert.deepEqual(questChecksSchema.parse(stagesOf([{ ...PLAN_STAGE, checks: [notRun] }])).stages[0].checks, [
    { id: "product-test", name: "Product test", result: "not_run", ran_by: { kind: "engine" } },
  ]);
});

test("plan nodes are read from the portfolio with the reason each one waits, and nothing else", async () => {
  const engine = {
    plans: [
      {
        id: "plan-checkout",
        title: "Checkout retry",
        max_active: 1,
        deadline_ms: null,
        total_runs: 1,
        stopped: false,
        finished_at_ms: null,
        runs: [{ number: 1, due_at_ms: 0, completed_at_ms: null, nodes: questFixtures.QUEST_PLAN.runs[0].nodes.map((node) => ({ ...node, priority: 0, depends_on: [], task_state: null })) }],
      },
    ],
  };
  await withResponses([{ body: engine }], async (calls) => {
    assert.deepEqual(await createSettingsClient("token").questPlans(), [questFixtures.QUEST_PLAN]);
    assert.equal(calls[0].path, "/v2/portfolio/plans");
  });
});

test("a plan node in a phase the engine does not write is refused", () => {
  const [node] = questFixtures.QUEST_PLAN.runs[0].nodes;
  assert.equal(questPlanSchema.safeParse({ ...questFixtures.QUEST_PLAN, runs: [{ nodes: [{ ...node, phase: "sleeping" }] }] }).success, false);
});

test("a gate receipt with a status the engine does not write is refused", () => {
  assert.equal(gateReceiptSchema.safeParse({ ...questFixtures.GATE_PASSED, status: "green" }).success, false);
});

test("a rule count below zero is refused", () => {
  assert.equal(projectRuleSchema.safeParse({ ...questFixtures.RULES[0], previous_count: -1 }).success, false);
});

test("a rule with no count before it is read", () => {
  assert.equal(projectRuleSchema.parse({ ...questFixtures.RULES[0], previous_count: null }).previous_count, null);
});

test("a quest stored before tiers existed is read with no tier and the engine's note", () => {
  const report = questChecksSchema.parse({ ...questFixtures.QUEST_CHECKS, tier: null, tier_note: "No checking tier was recorded" });
  assert.equal(report.tier, null);
  assert.equal(report.tier_note, "No checking tier was recorded");
});

test("a check run on work that is not committed yet is read without a commit", () => {
  const [check] = questChecksSchema.parse(stagesOf([{ ...PLAN_STAGE, checks: [{ ...PASSED_CHECK, commit: undefined }] }])).stages[0].checks;
  assert.equal(check.result === "passed" ? check.commit : "not passed", undefined);
});

test("an endpoint the engine does not serve yet fails as a 404", async () => {
  await withResponses([{ status: 404, body: { error: "not found" } }], async () => {
    await assert.rejects(createSettingsClient("token").accounts(), (error: unknown) => error instanceof ApiError && error.status === 404);
  });
});

test("the CEO runner is null before setup and reads the bound chat after", async () => {
  await withResponses([{ body: { ceo: null } }], async (calls) => {
    assert.equal(await createSettingsClient("token").ceoRunner(), null);
    assert.equal(calls.length, 1);
  });
  await withResponses([{ body: { ceo: { project_id: "atlas", chat_id: "ceo-1" } } }, { body: { chat: { id: "ceo-1", kind: "codex", model: null } } }], async (calls) => {
    assert.deepEqual(await createSettingsClient("token").ceoRunner(), { chat_id: "ceo-1", harness: "codex", model: null });
    assert.equal(calls[1].path, "/v2/chats/ceo-1");
  });
});

test("a project's files are read from its own path as a list of paths", async () => {
  const body = { files: [{ path: "README.md", kind: "file" }, { path: "src/main.rs", kind: "file" }], truncated: false };
  await withResponses([{ body }], async (calls) => {
    assert.deepEqual(await createSettingsClient("token").projectFiles("task 1"), ["README.md", "src/main.rs"]);
    assert.equal(calls[0].path, "/v2/projects/task%201/files");
  });
});

const UNREADABLE_FILE_LISTS: readonly (readonly [string, unknown])[] = [
  ["an entry without a path", { files: [{ kind: "file" }], truncated: false }],
  ["an entry that is not a file", { files: [{ path: "src", kind: "directory" }], truncated: false }],
  ["no files list", { truncated: false }],
];

for (const [name, body] of UNREADABLE_FILE_LISTS) {
  test(`a file list with ${name} is refused`, async () => {
    await withResponses([{ body }], async () => {
      await assert.rejects(createSettingsClient("token").projectFiles("atlas"), /does not understand/);
    });
  });
}

test("connectors come from the catalog with missing fields defaulted", async () => {
  await withResponses([{ body: { revision: 3, document: { mcp_servers: [{ id: "github", label: "GitHub", transport: { kind: "http", url: "https://mcp.example" } }] } } }], async () => {
    assert.deepEqual(await createSettingsClient("token").connectors(), [{ id: "github", label: "GitHub", enabled: false, allowed_tools: [] }]);
  });
});
